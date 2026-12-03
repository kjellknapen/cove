use crate::{
    Result,
    application::board::{Action, TicketStore, ingest},
    domain::ticket::{Column, Event, EventKind, Harness, Ticket},
    infrastructure::{
        cairn::{self, AdapterStatus},
        claude_setup::ClaudeSetup,
        codex_setup::NotifySetup,
        paths::{data_dir, now},
        settings::Settings,
        sqlite::SqliteStore,
    },
};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, RichText, Stroke,
};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub const INK: Color32 = Color32::from_rgb(21, 21, 21);
pub const PAPER: Color32 = Color32::from_rgb(228, 227, 224);
pub const CARD: Color32 = Color32::from_rgb(244, 243, 240);
pub const BLUE: Color32 = Color32::from_rgb(156, 201, 255);
const MUTED: Color32 = Color32::from_rgb(74, 78, 75);

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Board,
    Inbox,
    Harnesses,
}

pub struct Desktop {
    logo: egui::TextureHandle,
    codex_setup: std::result::Result<NotifySetup, String>,
    claude_setup: std::result::Result<ClaudeSetup, String>,
    _lock: Option<std::fs::File>,
    store: SqliteStore,
    tickets: Vec<Ticket>,
    directory: Option<PathBuf>,
    settings: Settings,
    status: Arc<Mutex<AdapterStatus>>,
    stop: Arc<AtomicBool>,
    tab: Tab,
    harness: Option<Harness>,
    project: String,
    root_input: String,
    error: Option<String>,
    confirm_delete: bool,
    show_notch: bool,
    demo: bool,
    #[cfg(target_os = "macos")]
    native: Option<super::macos::NativeDesktop>,
}

pub fn run(demo: bool) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if demo {
                "Cove · Design preview"
            } else {
                "Cove"
            })
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 640.0])
            .with_icon(eframe::icon_data::from_png_bytes(
                super::branding::APP_ICON,
            )?)
            .with_app_id("be.nordapps.cove"),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Cove",
        options,
        Box::new(move |cc| {
            configure(&cc.egui_ctx);
            Ok(Box::new(Desktop::new(cc, demo).map_err(|error| {
                error as Box<dyn std::error::Error + Send + Sync>
            })?))
        }),
    )
    .map_err(|e| format!("Could not open desktop: {e}"))?;
    Ok(())
}

impl Desktop {
    fn new(cc: &eframe::CreationContext<'_>, demo: bool) -> Result<Self> {
        let directory = if demo { None } else { Some(data_dir()?) };
        let lock = directory
            .as_ref()
            .map(|directory| crate::infrastructure::paths::lock_desktop(directory))
            .transpose()?;
        let mut store = match &directory {
            Some(dir) => SqliteStore::open(&dir.join("board.sqlite"))?,
            None => SqliteStore::in_memory()?,
        };
        let mut settings = directory
            .as_ref()
            .map(|dir| Settings::load(dir))
            .transpose()?
            .unwrap_or_default();
        if demo {
            settings.notifications = false;
        }
        if demo {
            seed_demo(&mut store)?;
        } else {
            store.disconnect(None)?;
        }
        let tickets = store.tickets()?;
        let status = Arc::new(Mutex::new(AdapterStatus {
            connected: false,
            message: "NOT CONNECTED · choose your Cairn library".into(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        if let Some(dir) = &directory {
            cairn::start_worker(
                dir.clone(),
                cc.egui_ctx.clone(),
                status.clone(),
                stop.clone(),
            );
        }
        Ok(Self {
            logo: super::branding::texture(&cc.egui_ctx)?,
            codex_setup: NotifySetup::load().map_err(|error| error.to_string()),
            claude_setup: ClaudeSetup::load().map_err(|error| error.to_string()),
            _lock: lock,
            root_input: settings
                .cairn_root
                .clone()
                .or_else(|| {
                    std::env::var_os("HOME")
                        .and_then(|home| Settings::suggested_cairn_root(&PathBuf::from(home)))
                })
                .map_or(String::new(), |p| p.display().to_string()),
            store,
            tickets,
            directory,
            settings,
            status,
            stop,
            tab: Tab::Board,
            harness: None,
            project: String::new(),
            error: None,
            confirm_delete: false,
            show_notch: false,
            demo,
            #[cfg(target_os = "macos")]
            native: cc
                .winit_window()
                .map(|_| super::macos::NativeDesktop::new(cc.egui_ctx.clone(), !demo))
                .transpose()?,
        })
    }

    fn act(&mut self, number: i64, action: Action) {
        if let Err(error) = self.store.update(number, action) {
            self.error = Some(error.to_string());
        }
        self.refresh();
    }

    fn refresh(&mut self) {
        match self.store.tickets() {
            Ok(tickets) => self.tickets = tickets,
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn open(&mut self, ticket: &Ticket, ctx: &egui::Context) {
        match ticket.integration() {
            Harness::Cairn
                if ticket.origin_id().is_some()
                    && self.settings.cairn_root.is_some()
                    && !self.demo =>
            {
                let id = ticket.origin_id().unwrap();
                if crate::domain::ticket::valid_id(id) {
                    #[cfg(target_os = "macos")]
                    if let Err(error) = super::macos::open_url(&format!(
                        "http://127.0.0.1:{}/#{id}",
                        self.settings.cairn_port
                    )) {
                        self.error = Some(error.to_string());
                    }
                }
            }
            _ => {
                let command = match ticket.integration() {
                    Harness::Codex => format!("codex resume {}", ticket.conversation_id()),
                    Harness::ClaudeCode => format!("claude --resume {}", ticket.conversation_id()),
                    Harness::Cairn => {
                        format!("cairn-terminal --resume {}", ticket.conversation_id())
                    }
                };
                copy_text(ctx, &command);
                self.error = Some(format!("Resume command copied: {command}"));
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let (header, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 68.0), egui::Sense::hover());
        ui.painter().rect_filled(header, 0, INK);
        let inner = header.shrink2(egui::vec2(28.0, 0.0));
        let logo = egui::Rect::from_center_size(
            egui::pos2(inner.left() + 13.0, header.center().y),
            egui::vec2(34.67, 34.67),
        );
        ui.painter().image(
            self.logo.id(),
            logo,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        let mut wordmark = egui::text::LayoutJob::default();
        wordmark.append(
            "COVE",
            0.0,
            egui::TextFormat::simple(display_font(29.0), Color32::WHITE),
        );
        let galley = ui.painter().layout_job(wordmark);
        let text_position = egui::pos2(
            logo.right() + 10.0,
            header.center().y - galley.mesh_bounds.center().y,
        );
        let wordmark_bounds = galley.mesh_bounds.translate(text_position.to_vec2());
        let brand = logo.union(wordmark_bounds);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(
                    wordmark_bounds.right() + 29.0 * 0.07,
                    wordmark_bounds.bottom() - 29.0 * 0.17,
                ),
                egui::vec2(29.0 * 0.17, 29.0 * 0.17),
            ),
            0,
            BLUE,
        );
        ui.painter().galley(text_position, galley, Color32::WHITE);
        ui.interact(brand, ui.scope_id().with("brand"), egui::Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Cove"));
        let tabs = [
            (Tab::Board, "BOARD"),
            (Tab::Inbox, "INBOX"),
            (Tab::Harnesses, "HARNESSES"),
        ];
        let widths = tabs.map(|(_, text)| {
            ui.painter()
                .layout_no_wrap(text.into(), FontId::monospace(14.0), Color32::WHITE)
                .size()
                .x
                + 20.0
        });
        let navigation_width = widths.iter().sum::<f32>() + 48.0;
        let navigation =
            egui::Rect::from_center_size(header.center(), egui::vec2(navigation_width, 44.0));
        let mut nav = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("navigation")
                .max_rect(navigation)
                .layout(Layout::left_to_right(Align::Center)),
        );
        nav.spacing_mut().item_spacing.x = 24.0;
        for ((tab, text), width) in tabs.into_iter().zip(widths) {
            let response = nav.add_sized(
                egui::vec2(width, 36.0),
                egui::Button::new(mono(
                    text,
                    14.0,
                    if self.tab == tab {
                        BLUE
                    } else {
                        Color32::WHITE
                    },
                ))
                .fill(INK)
                .stroke(Stroke::NONE),
            );
            if response.clicked() {
                self.tab = tab;
            }
            if self.tab == tab {
                nav.painter().line_segment(
                    [
                        response.rect.left_bottom() + egui::vec2(0.0, 3.0),
                        response.rect.right_bottom() + egui::vec2(0.0, 3.0),
                    ],
                    Stroke::new(2.0, BLUE),
                );
            }
        }
        let mut status = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("local-status")
                .max_rect(inner)
                .layout(Layout::right_to_left(Align::Center)),
        );
        Frame::new()
            .fill(BLUE)
            .inner_margin(Margin::symmetric(10, 5))
            .show(&mut status, |ui| {
                ui.label(mono(
                    if self.demo {
                        "DEMO / LOCAL ONLY"
                    } else {
                        "LOCAL ONLY"
                    },
                    12.0,
                    INK,
                ));
            });
    }

    fn heading(&mut self, ui: &mut egui::Ui, title: &str) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(display_font(80.0)).color(INK));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline_button(ui, "NOTCH ↗", false)
                    .on_hover_text("Show attention near the top of the screen")
                    .clicked()
                {
                    self.toggle_notch();
                }
            });
        });
        ui.add_space(8.0);
    }

    fn filters(&mut self, ui: &mut egui::Ui) {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(mono("PROJECT /", 11.0, MUTED));
                let mut projects: Vec<String> = self
                    .tickets
                    .iter()
                    .map(|t| t.project().to_owned())
                    .filter(|p| !p.is_empty())
                    .collect();
                projects.sort();
                projects.dedup();
                egui::ComboBox::from_id_salt("project")
                    .selected_text(mono(
                        if self.project.is_empty() {
                            "ALL PROJECTS"
                        } else {
                            &self.project
                        },
                        11.0,
                        INK,
                    ))
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.project, String::new(), "ALL PROJECTS");
                        for project in projects {
                            ui.selectable_value(&mut self.project, project.clone(), project);
                        }
                    });
                ui.add_space(16.0);
                for harness in [
                    None,
                    Some(Harness::Cairn),
                    Some(Harness::Codex),
                    Some(Harness::ClaudeCode),
                ] {
                    if ui
                        .selectable_label(
                            self.harness == harness,
                            mono(harness.map_or("ALL", Harness::label), 10.0, INK),
                        )
                        .clicked()
                    {
                        self.harness = harness;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let attention = self
                        .tickets
                        .iter()
                        .filter(|t| matches!(t.column(), Column::NeedsYou | Column::Review))
                        .count();
                    ui.label(mono(
                        &format!(
                            "{:02} TRACKED / {attention:02} NEED ATTENTION",
                            self.tickets.len()
                        ),
                        11.0,
                        MUTED,
                    ));
                });
            },
        );
        ui.add_space(22.0);
    }

    fn visible(&self, ticket: &Ticket) -> bool {
        self.harness.is_none_or(|h| ticket.integration() == h)
            && (self.project.is_empty() || ticket.project() == self.project)
    }

    fn board(&mut self, ui: &mut egui::Ui) {
        self.heading(ui, "BOARD_");
        self.filters(ui);
        let tickets: Vec<Ticket> = self
            .tickets
            .iter()
            .filter(|t| self.visible(t))
            .cloned()
            .collect();
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ((ui.available_width() - 64.0) / 5.0).max(230.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    for column in Column::ALL {
                        ui.allocate_ui_with_layout(
                            egui::vec2(width, ui.available_height()),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(width);
                                let color = column_color(column);
                                let (bar, _) = ui.allocate_exact_size(
                                    egui::vec2(width, 10.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(bar, 0, color);
                                ui.add_space(7.0);
                                let list: Vec<&Ticket> =
                                    tickets.iter().filter(|t| t.column() == column).collect();
                                ui.allocate_ui_with_layout(
                                    egui::vec2(width, 44.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.label(mono(column.label(), 13.0, INK));
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(format!("{:02}", list.len()))
                                                        .font(display_font(32.0))
                                                        .color(INK),
                                                );
                                            },
                                        );
                                    },
                                );
                                ui.add_space(9.0);
                                if list.is_empty() {
                                    Frame::new()
                                        .stroke(Stroke::new(1.0, Color32::from_gray(184)))
                                        .inner_margin(18)
                                        .show(ui, |ui| {
                                            ui.set_min_width(width - 38.0);
                                            ui.set_min_height(76.0);
                                            ui.label(mono(
                                                if tickets.is_empty() {
                                                    "NO CONVERSATIONS YET"
                                                } else {
                                                    "ALL CLEAR"
                                                },
                                                11.0,
                                                MUTED,
                                            ));
                                            ui.add_space(10.0);
                                            ui.label(
                                                RichText::new(if tickets.is_empty() {
                                                    "Connect a harness to get started."
                                                } else {
                                                    "Room for what comes next."
                                                })
                                                .size(12.0)
                                                .color(MUTED),
                                            );
                                        });
                                }
                                for ticket in list {
                                    self.card(ui, ticket, width);
                                    ui.add_space(10.0);
                                }
                            },
                        );
                    }
                });
            });
    }

    fn card(&mut self, ui: &mut egui::Ui, ticket: &Ticket, width: f32) {
        Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0, INK))
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_min_width(width - 30.0);
                ui.set_max_width(width - 30.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 26.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.label(mono(&format!("#{:04}", ticket.number), 12.0, INK));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            Frame::new()
                                .stroke(Stroke::new(1.0, INK))
                                .inner_margin(Margin::symmetric(6, 3))
                                .show(ui, |ui| {
                                    ui.label(mono(ticket.integration().label(), 10.0, INK));
                                });
                        });
                    },
                );
                ui.add_space(12.0);
                ui.add(
                    egui::Label::new(RichText::new(ticket.title()).size(18.0).color(INK)).wrap(),
                );
                ui.add_space(9.0);
                ui.label(mono(
                    &format!("{} / {}", ticket.project(), age(ticket.occurred_at())),
                    10.0,
                    MUTED,
                ));
                ui.add_space(10.0);
                let (bar, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 5.0),
                    egui::Sense::hover(),
                );
                ui.painter()
                    .rect_filled(bar, 0, column_color(ticket.column()));
                ui.add_space(8.0);
                ui.label(mono(ticket.execution().label(), 9.0, MUTED));
                if !ticket.reason().is_empty() && ticket.column() != Column::Done {
                    ui.label(RichText::new(ticket.reason()).size(11.0).color(MUTED));
                }
                ui.add_space(8.0);
                let label = if ticket.integration() != Harness::Cairn || self.demo {
                    "COPY RESUME >".into()
                } else {
                    format!("OPEN IN {} >", ticket.integration().label())
                };
                if ui
                    .add(egui::Button::new(mono(&label, 11.0, INK)).frame(false))
                    .clicked()
                {
                    self.open(ticket, ui.ctx());
                }
                ui.horizontal_wrapped(|ui| {
                    if ticket.column() != Column::Done
                        && outline_button(ui, "DONE", false)
                            .on_hover_text("Accept this work as finished")
                            .clicked()
                    {
                        self.act(ticket.number, Action::Done);
                    }
                    if !matches!(
                        ticket.column(),
                        Column::Done | Column::Paused | Column::NeedsYou
                    ) && outline_button(ui, "PAUSE", false)
                        .on_hover_text("Pause tracking; does not interrupt the agent")
                        .clicked()
                    {
                        self.act(ticket.number, Action::Pause);
                    }
                    if ticket.notification() && outline_button(ui, "LATER", false).clicked() {
                        self.act(ticket.number, Action::Later);
                    }
                });
            });
    }

    fn inbox(&mut self, ui: &mut egui::Ui) {
        self.heading(ui, "INBOX_");
        self.filters(ui);
        let mut tickets: Vec<Ticket> = self
            .tickets
            .iter()
            .filter(|t| self.visible(t) && matches!(t.column(), Column::NeedsYou | Column::Review))
            .cloned()
            .collect();
        tickets.sort_by_key(|t| {
            (
                t.column() != Column::NeedsYou,
                std::cmp::Reverse(t.occurred_at()),
            )
        });
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if tickets.is_empty() {
                Frame::new().fill(CARD).stroke(Stroke::new(1.0, Color32::from_gray(184))).inner_margin(24).show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 2.0).max(0.0));
                    ui.label(mono("ALL CLEAR", 14.0, INK));
                    ui.add_space(10.0);
                    ui.label(RichText::new("Nothing needs your attention. New questions and results will appear here.").size(14.0).color(MUTED));
                });
            }
            for ticket in &tickets {
                self.card(ui, ticket, ui.available_width().min(760.0));
                ui.add_space(12.0);
            }
        });
    }

    fn harnesses(&mut self, ui: &mut egui::Ui) {
        self.heading(ui, "HARNESSES_");
        egui::ScrollArea::vertical().show(ui, |ui| {
            let status = self.status.lock().unwrap().clone();
            for harness in [Harness::Cairn, Harness::Codex, Harness::ClaudeCode] {
                Frame::new().fill(CARD).stroke(Stroke::new(1.0, INK)).inner_margin(24).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(harness.label()).font(display_font(30.0)).color(INK));
                    ui.add_space(8.0);
                    match harness {
                        Harness::Cairn => {
                            ui.label(mono(&status.message, 12.0, if status.connected { INK } else { MUTED }));
                            ui.add_space(12.0);
                            ui.label("Choose the Cairn library folder: the --root path in your cairn shell function. Cove does not need the function or launch command.");
                            ui.label("For the standard setup this is ~/code/cairn, not the project where you run Cairn. The local host uses port 4317.");
                            ui.horizontal(|ui| {
                                ui.label(mono("LIBRARY FOLDER", 11.0, INK));
                                ui.add(egui::TextEdit::singleline(&mut self.root_input).font(FontId::monospace(14.0)).min_size(egui::vec2(0.0, 44.0)).desired_width(400.0).hint_text("/absolute/path/to/cairn"));
                                ui.label(mono("PORT", 11.0, INK));
                                ui.add(egui::DragValue::new(&mut self.settings.cairn_port).range(1..=65535));
                            });
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                if outline_button(ui, "CONNECT", true).clicked() {
                                    self.settings.cairn_root = Some(PathBuf::from(self.root_input.trim()));
                                    self.save_settings();
                                }
                                if outline_button(ui, "DISCONNECT", false).clicked() {
                                    self.settings.cairn_root = None;
                                    self.save_settings();
                                }
                            });
                        }
                        Harness::Codex => {
                            match &self.codex_setup {
                                Ok(setup) if setup.configured => {
                                    ui.label(mono("CONFIGURED / Cove notification hook detected", 12.0, INK));
                                    ui.add_space(12.0);
                                    ui.label("Your notify entry already points to Cove. No additional entry is needed. Restart Codex if you added it during this session.");
                                }
                                Ok(setup) => {
                                    ui.label(mono(if setup.preserving_handler { "EXISTING HANDLER / Combined configuration available" } else { "NOT CONFIGURED / Completion hook" }, 12.0, MUTED));
                                    ui.add_space(12.0);
                                    ui.label(if setup.preserving_handler { "You already have a notify handler. Replace that one entry with the combined line below to notify Cove and preserve the existing handler. Do not add a second notify key." } else { "Add this at the top level of your user ~/.codex/config.toml, then restart Codex:" });
                                    ui.add_space(8.0);
                                    ui.add(egui::Label::new(mono(&setup.config_line, 12.0, INK)).wrap());
                                    if outline_button(ui, "COPY CONFIG", false).clicked() { copy_text(ui.ctx(), &setup.config_line); }
                                }
                                Err(error) => { ui.label(error); }
                            }
                            if outline_button(ui, "RECHECK CONFIG", false).clicked() { self.codex_setup = NotifySetup::load().map_err(|error| error.to_string()); }
                            ui.add_space(8.0);
                            ui.label("Completion creates Review. Running, approval requests and interruptions are unknown through this hook. Resume commands are copied, never executed.");
                        }
                        Harness::ClaudeCode => {
                            match &self.claude_setup {
                                Ok(setup) => {
                                    ui.label(mono(if setup.disabled { "DISABLED / Claude has disableAllHooks enabled" } else if setup.configured { "CONFIGURED / Cove lifecycle hooks detected" } else { "NOT CONFIGURED / Lifecycle hooks" }, 12.0, if setup.configured && !setup.disabled { INK } else { MUTED }));
                                    ui.add_space(12.0);
                                    ui.label("Prompt submission starts Working; a finished response becomes Review; API failures become Paused. Session start/end sets execution to Unknown. Approvals and questions are not tracked yet.");
                                    if !setup.configured {
                                        ui.add_space(8.0);
                                        ui.label("Merge the copied hooks object into ~/.claude/settings.json, keeping your other settings. Your existing user hooks are included. Restart Claude Code after saving.");
                                        if outline_button(ui, "COPY HOOKS CONFIG", false).clicked() { copy_text(ui.ctx(), &setup.config_json); }
                                        egui::CollapsingHeader::new("Preview hooks configuration").show(ui, |ui| { ui.add(egui::Label::new(mono(&setup.config_json, 10.0, INK)).wrap()); });
                                    }
                                    if setup.disabled { ui.label("Enable hooks in Claude Code before expecting events; Cove does not change this setting."); }
                                }
                                Err(error) => { ui.label(error); }
                            }
                            if outline_button(ui, "RECHECK CLAUDE CONFIG", false).clicked() { self.claude_setup = ClaudeSetup::load().map_err(|error| error.to_string()); }
                            ui.add_space(8.0);
                            ui.label("Uses main-session hooks with prompt_id. Resume commands are copied, never executed. No prompts, responses or transcripts are stored.");
                            ui.label("Hook-only status: Ctrl+C and hard crashes have no reliable signal. The last state stays visible until another hook or a Cove restart.");
                        }
                    }
                });
                ui.add_space(16.0);
            }
            Frame::new().fill(INK).inner_margin(24).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.set_min_width(ui.available_width());
                ui.label(mono("YOUR MAC. YOUR CONTEXT.", 14.0, BLUE));
                ui.add_space(10.0);
                ui.visuals_mut().override_text_color = Some(Color32::WHITE);
                if ui.checkbox(&mut self.settings.notifications, "Show notch notifications").changed() { self.save_settings(); }
                ui.label("Titles and short status reasons only. No chat, provider credentials or transcript storage.");
                ui.add_space(14.0);
                if self.confirm_delete {
                    ui.horizontal(|ui| {
                        if outline_button(ui, "CONFIRM REMOVE ALL LOCAL TICKETS", true).clicked() {
                            match self.store.remove_all() { Ok(()) => { self.confirm_delete = false; self.refresh(); }, Err(error) => self.error = Some(error.to_string()) }
                        }
                        if outline_button(ui, "CANCEL", false).clicked() { self.confirm_delete = false; }
                    });
                    ui.label("Disconnect Cairn first to prevent active conversations from being tracked again.");
                } else if outline_button(ui, "REMOVE LOCAL TICKETS", false).clicked() { self.confirm_delete = true; }
            });
        });
    }

    fn save_settings(&mut self) {
        if let Some(directory) = &self.directory {
            if let Err(error) = self.settings.save(directory) {
                self.error = Some(error.to_string());
            }
        } else {
            self.error = Some("Design preview: integration settings are not saved.".into());
        }
    }

    fn toggle_notch(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(native) = &mut self.native
            && native.is_expanded()
        {
            native.dismiss();
            self.show_notch = false;
            return;
        }
        self.show_notch = true;
    }
}

impl eframe::App for Desktop {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.refresh();
        ctx.request_repaint_after(Duration::from_secs(1));
        #[cfg(target_os = "macos")]
        {
            let actions = self
                .native
                .as_mut()
                .map_or_else(Vec::new, |native| native.drain_actions());
            for action in actions {
                match action {
                    super::macos::NativeAction::Board => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    super::macos::NativeAction::Notch => self.toggle_notch(),
                    super::macos::NativeAction::Expand => self.show_notch = true,
                    super::macos::NativeAction::Quit => {
                        self.stop.store(true, Ordering::Relaxed);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    super::macos::NativeAction::Open(number) => {
                        if let Some(ticket) =
                            self.tickets.iter().find(|t| t.number == number).cloned()
                        {
                            self.open(&ticket, ctx);
                        }
                    }
                    super::macos::NativeAction::Later(number) => self.act(number, Action::Later),
                    super::macos::NativeAction::Hide => self.show_notch = false,
                }
            }
            let attention: Vec<Ticket> = self
                .tickets
                .iter()
                .filter(|t| t.notification())
                .cloned()
                .collect();
            if let Some(native) = &mut self.native {
                native.update(&attention, self.show_notch, self.settings.notifications);
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.stop.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
        ui.painter().rect_filled(ui.max_rect(), 0, PAPER);
        self.header(ui);
        let (body, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let inner = body.shrink(28.0);
        let painter = ui.painter().with_clip_rect(body);
        let grid_stroke = Stroke::new(1.0, INK.gamma_multiply(0.14));
        for index in 0..=(inner.width() / 80.0).ceil() as i32 {
            let x = inner.left() + index as f32 * 80.0;
            painter.line_segment(
                [egui::pos2(x, body.top()), egui::pos2(x, body.bottom())],
                grid_stroke,
            );
        }
        for index in 0..=(body.height() / 80.0).ceil() as i32 {
            let y = body.top() + index as f32 * 80.0;
            painter.line_segment(
                [egui::pos2(inner.left(), y), egui::pos2(inner.right(), y)],
                grid_stroke,
            );
        }
        let footer =
            egui::Rect::from_min_max(egui::pos2(inner.left(), inner.bottom() - 44.0), inner.max);
        let error_height = if self.error.is_some() { 48.0 } else { 0.0 };
        let content = egui::Rect::from_min_max(
            inner.min,
            egui::pos2(inner.right(), footer.top() - 20.0 - error_height),
        );
        let mut page = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("page")
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
        );
        page.set_clip_rect(content);
        match self.tab {
            Tab::Board => self.board(&mut page),
            Tab::Inbox => self.inbox(&mut page),
            Tab::Harnesses => self.harnesses(&mut page),
        }
        if let Some(error) = self.error.clone() {
            let alert = egui::Rect::from_min_max(
                egui::pos2(inner.left(), footer.top() - 56.0),
                egui::pos2(inner.right(), footer.top() - 12.0),
            );
            let dismiss = egui::Rect::from_center_size(
                egui::pos2(alert.right() - 34.0, alert.center().y),
                egui::vec2(68.0, 28.0),
            );
            let message = egui::Rect::from_min_max(
                alert.min,
                egui::pos2(dismiss.left() - 12.0, alert.bottom()),
            );
            ui.put(
                message,
                egui::Label::new(RichText::new(error).size(12.0).color(INK)).wrap(),
            );
            if ui
                .put(
                    dismiss,
                    egui::Button::new(mono("DISMISS", 10.0, INK))
                        .fill(CARD)
                        .stroke(Stroke::new(1.0, INK)),
                )
                .clicked()
            {
                self.error = None;
            }
        }
        painter.rect_filled(footer, 0, BLUE);
        let mut footer_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("footer")
                .max_rect(footer.shrink2(egui::vec2(18.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        footer_ui.label(mono(
            "CHAT STAYS IN CAIRN OR THE ORIGINATING HARNESS.",
            11.0,
            INK,
        ));
        footer_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(mono(
                if self.demo {
                    "ISOLATED DESIGN PREVIEW"
                } else {
                    "COVE / 0.1"
                },
                10.0,
                INK,
            ));
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn configure(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "display".into(),
        Arc::new(egui::FontData::from_static(super::branding::DISPLAY_FONT)),
    );
    fonts
        .families
        .insert(FontFamily::Name("display".into()), vec!["display".into()]);
    fonts.font_data.insert(
        "mono".into(),
        Arc::new(egui::FontData::from_static(super::branding::MONO_FONT)),
    );
    fonts
        .families
        .get_mut(&FontFamily::Monospace)
        .unwrap()
        .insert(0, "mono".into());
    fonts.font_data.insert(
        "body".into(),
        Arc::new(egui::FontData::from_static(super::branding::BODY_FONT)),
    );
    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "body".into());
    ctx.set_fonts(fonts);
    let mut style = egui::Style {
        visuals: egui::Visuals::light(),
        ..Default::default()
    };
    style.visuals.panel_fill = PAPER;
    style.visuals.window_fill = CARD;
    style.visuals.text_edit_bg_color = Some(CARD);
    style.visuals.override_text_color = Some(INK);
    style.visuals.selection.bg_fill = BLUE;
    style.visuals.selection.stroke = Stroke::new(1.0, INK);
    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.open,
    ] {
        widget.corner_radius = CornerRadius::ZERO;
        widget.bg_stroke = Stroke::new(1.0, INK);
    }
    style.visuals.widgets.inactive.bg_fill = CARD;
    style.spacing.button_padding = egui::vec2(7.0, 5.0);
    style.animation_time = 0.0;
    ctx.set_theme(egui::Theme::Light);
    ctx.set_style_of(egui::Theme::Light, style);
}

fn mono(text: &str, size: f32, color: Color32) -> RichText {
    RichText::new(text).monospace().size(size).color(color)
}
fn display_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

fn outline_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let background = ui.painter().add(egui::Shape::Noop);
    let text_color = if !ui.is_enabled() {
        if selected { CARD } else { MUTED }
    } else if selected {
        Color32::WHITE
    } else {
        INK
    };
    let width = ui
        .painter()
        .layout_no_wrap(label.into(), FontId::monospace(12.0), text_color)
        .size()
        .x
        + 44.0;
    let response = ui.add(
        egui::Button::new(mono(label, 12.0, text_color))
            .min_size(egui::vec2(width, 44.0))
            .frame(false),
    );
    let fill = if selected {
        INK
    } else if response.hovered() && ui.is_enabled() {
        BLUE
    } else {
        CARD
    };
    ui.painter().set(
        background,
        egui::Shape::convex_polygon(
            super::branding::chamfer(response.rect.shrink(0.5)),
            fill,
            Stroke::new(1.0, INK),
        ),
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(3.0),
            0,
            Stroke::new(
                2.0,
                if ui.visuals().override_text_color == Some(Color32::WHITE) {
                    BLUE
                } else {
                    INK
                },
            ),
            egui::StrokeKind::Outside,
        );
    }
    response
}

fn column_color(column: Column) -> Color32 {
    match column {
        Column::NeedsYou | Column::Review => BLUE,
        Column::Working => INK,
        Column::Paused | Column::Done => Color32::from_rgb(122, 127, 123),
    }
}

pub(super) fn age(at: u64) -> String {
    let seconds = now().saturating_sub(at) / 1000;
    if seconds < 60 {
        "JUST NOW".into()
    } else if seconds < 3600 {
        format!("{}M AGO", seconds / 60)
    } else if seconds < 86400 {
        format!("{}H AGO", seconds / 3600)
    } else {
        format!("{}D AGO", seconds / 86400)
    }
}

fn copy_text(_ctx: &egui::Context, value: &str) {
    #[cfg(target_os = "macos")]
    super::macos::copy_text(value);
}

fn seed_demo(store: &mut dyn TicketStore) -> Result<()> {
    let examples = [
        (
            Harness::Cairn,
            "Approve write to prod config",
            "platform",
            EventKind::NeedsInput,
            "An approval is waiting in Cairn",
        ),
        (
            Harness::Codex,
            "Choose a migration strategy",
            "api",
            EventKind::NeedsInput,
            "Two options need your decision",
        ),
        (
            Harness::Cairn,
            "Audit unused dependencies",
            "cove",
            EventKind::Started,
            "",
        ),
        (
            Harness::ClaudeCode,
            "Refactor settings loader",
            "cairn",
            EventKind::Started,
            "",
        ),
        (
            Harness::Cairn,
            "Draft release notes 4.2",
            "cairn",
            EventKind::Completed,
            "",
        ),
        (
            Harness::Codex,
            "Add workspace filters",
            "cove",
            EventKind::Completed,
            "",
        ),
        (
            Harness::Cairn,
            "Review deployment options",
            "platform",
            EventKind::Interrupted,
            "Stopped by you",
        ),
        (
            Harness::Codex,
            "Bump lockfile",
            "cove",
            EventKind::Completed,
            "",
        ),
        (
            Harness::ClaudeCode,
            "Fix flaky auth test",
            "api",
            EventKind::Completed,
            "",
        ),
    ];
    for (index, (harness, title, project, kind, reason)) in examples.into_iter().enumerate() {
        let event = Event {
            integration: harness,
            conversation_id: format!("demo-{}", index + 1),
            event_id: format!("demo-event-{index}"),
            turn_id: "demo-turn".into(),
            kind,
            occurred_at: now() - (index as u64 + 1) * 60_000,
            sequence: None,
            title: title.into(),
            project: project.into(),
            reason: reason.into(),
            origin_id: None,
        };
        ingest(store, &event, now())?;
        if index >= 7 {
            store.update(index as i64 + 1, Action::Done)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App;

    fn text_bounds(shapes: &[egui::epaint::ClippedShape], text: &str) -> egui::Rect {
        shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(shape) if shape.galley.job.text == text => {
                    Some(shape.galley.mesh_bounds.translate(shape.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing text: {text}"))
    }

    #[test]
    fn chamfered_controls_keep_keyboard_activation_and_disabled_state() {
        let ctx = egui::Context::default();
        configure(&ctx);
        let mut center = egui::Pos2::ZERO;
        for (frame, (enabled, selected)) in [
            (true, false),
            (true, false),
            (true, false),
            (false, false),
            (true, true),
        ]
        .into_iter()
        .enumerate()
        {
            let events = match frame {
                1 => vec![egui::Event::PointerMoved(center)],
                2 | 3 => vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                _ => Vec::new(),
            };
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    if !enabled {
                        ui.disable();
                    }
                    let response = outline_button(ui, "OPEN", selected);
                    center = response.rect.center();
                    assert!(response.rect.height() >= 44.0);
                    assert!(response.rect.width() >= 72.0);
                    if frame == 1 {
                        response.request_focus();
                    }
                    assert_eq!(response.clicked(), frame == 2);
                },
            );
            let fill = match frame {
                1 | 2 => BLUE,
                3 => CARD.gamma_multiply(ctx.style_of(egui::Theme::Light).visuals.disabled_alpha),
                4 => INK,
                _ => CARD,
            };
            assert!(
                output.shapes.iter().any(|clipped| matches!(&clipped.shape,
                    egui::Shape::Path(path) if path.closed && path.points.len() == 5
                        && path.fill == fill
                )),
                "Missing chamfered background in frame {frame}"
            );
            if frame == 2 {
                assert!(output.shapes.iter().any(|clipped| matches!(&clipped.shape,
                    egui::Shape::Rect(rect) if rect.stroke.width == 2.0 && rect.stroke.color == INK
                )));
            }
            output.textures_delta.clear();
        }
    }

    #[test]
    fn brand_text_pairings_have_readable_contrast() {
        fn luminance(color: Color32) -> f64 {
            let linear = |channel: u8| {
                let channel = f64::from(channel) / 255.0;
                if channel <= 0.04045 {
                    channel / 12.92
                } else {
                    ((channel + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
        }
        for (text, background) in [
            (INK, BLUE),
            (INK, PAPER),
            (INK, CARD),
            (MUTED, PAPER),
            (MUTED, CARD),
            (Color32::WHITE, INK),
        ] {
            let (a, b) = (luminance(text), luminance(background));
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
        }
    }

    #[test]
    fn header_navigation_and_brand_remain_centered_at_different_widths() {
        let ctx = egui::Context::default();
        configure(&ctx);
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut desktop = Desktop::new(&cc, true).unwrap();
        for width in [900.0, 1440.0, 1920.0] {
            for demo in [true, false] {
                desktop.demo = demo;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 900.0),
                        )),
                        ..Default::default()
                    },
                    |ui| desktop.header(ui),
                );
                let navigation = text_bounds(&output.shapes, "BOARD")
                    .union(text_bounds(&output.shapes, "INBOX"))
                    .union(text_bounds(&output.shapes, "HARNESSES"));
                assert!(
                    (navigation.center().x - width / 2.0).abs() <= 1.0,
                    "Navigation is centered at {} instead of {}",
                    navigation.center().x,
                    width / 2.0
                );
                let logo = output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        egui::Shape::Mesh(mesh) if mesh.texture_id == desktop.logo.id() => {
                            Some(mesh.calc_bounds())
                        }
                        _ => None,
                    })
                    .unwrap();
                let wordmark = text_bounds(&output.shapes, "COVE");
                assert!((logo.center().y - wordmark.center().y).abs() <= 0.1);
                output.textures_delta.clear();
            }
        }
    }

    #[test]
    fn filters_fit_the_minimum_supported_window_width() {
        let ctx = egui::Context::default();
        configure(&ctx);
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut desktop = Desktop::new(&cc, true).unwrap();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(844.0, 200.0),
                )),
                ..Default::default()
            },
            |ui| {
                desktop.filters(ui);
                assert!(
                    ui.min_rect().right() <= 845.0,
                    "Filter toolbar overflows: {}",
                    ui.min_rect().right()
                );
            },
        );
        output.textures_delta.clear();
    }

    #[test]
    fn desktop_pages_fill_the_window_and_keep_the_footer_at_the_bottom() {
        let ctx = egui::Context::default();
        configure(&ctx);
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut desktop = Desktop::new(&cc, true).unwrap();
        let mut frame = eframe::Frame::_new_kittest();
        for populated in [true, false] {
            if !populated {
                desktop.store.remove_all().unwrap();
                desktop.refresh();
            }
            for size in [[900.0, 640.0], [1440.0, 900.0]] {
                for tab in [Tab::Board, Tab::Inbox, Tab::Harnesses] {
                    for error in [
                        None,
                        Some("Resume command copied: codex resume session-1".to_owned()),
                    ] {
                        desktop.tab = tab;
                        desktop.error = error;
                        let rect = egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(size[0], size[1]),
                        );
                        let mut output = ctx.run_ui(
                            egui::RawInput {
                                screen_rect: Some(rect),
                                ..Default::default()
                            },
                            |ui| {
                                desktop.ui(ui, &mut frame);
                                assert!(ui.min_rect().is_finite());
                                assert!(ui.min_rect().bottom() <= size[1] + 1.0);
                                assert!(ui.min_rect().right() <= size[0] + 1.0);
                            },
                        );
                        output.textures_delta.clear();
                        assert!(output.shapes.iter().any(|clipped| matches!(&clipped.shape, egui::Shape::Rect(shape) if shape.fill == PAPER && shape.rect.contains_rect(rect))));
                        let footer_text = text_bounds(
                            &output.shapes,
                            "CHAT STAYS IN CAIRN OR THE ORIGINATING HARNESS.",
                        );
                        let footer = output
                            .shapes
                            .iter()
                            .find_map(|clipped| match &clipped.shape {
                                egui::Shape::Rect(shape)
                                    if shape.fill == BLUE
                                        && shape.rect.contains_rect(footer_text) =>
                                {
                                    Some(shape.rect)
                                }
                                _ => None,
                            })
                            .unwrap();
                        assert!(
                            (footer.bottom() - (size[1] - 28.0)).abs() <= 0.1,
                            "Footer {footer:?} for size {size:?}"
                        );
                        assert!((footer.height() - 44.0).abs() <= 0.1);
                    }
                }
            }
        }
    }
}
