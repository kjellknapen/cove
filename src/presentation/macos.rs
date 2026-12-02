use crate::{
    Result,
    domain::ticket::{Column, Ticket},
};
use eframe::egui;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSBox, NSBoxType, NSButton, NSColor, NSFont, NSImage, NSImageView, NSPanel,
    NSPasteboard, NSPasteboardTypeString, NSScreen, NSTextField, NSTitlePosition, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSData, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

#[derive(Clone, Copy)]
pub enum NativeAction {
    Board,
    Notch,
    Quit,
    Open(i64),
    Later(i64),
    Hide,
}

pub struct ActionState {
    actions: RefCell<Vec<NativeAction>>,
    context: egui::Context,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ActionState]
    struct PanelActions;

    unsafe impl NSObjectProtocol for PanelActions {}

    impl PanelActions {
        #[unsafe(method(performAction:))]
        fn perform_action(&self, sender: &NSButton) {
            let tag = sender.tag();
            let action = match tag {
                -1 => NativeAction::Board,
                -2 => NativeAction::Hide,
                number if number % 2 == 0 => NativeAction::Open((number / 2) as i64),
                number => NativeAction::Later((number / 2) as i64),
            };
            self.ivars().actions.borrow_mut().push(action);
            self.ivars().context.request_repaint();
        }
    }
);

pub struct NativeDesktop {
    panel: Retained<NSPanel>,
    actions: Retained<PanelActions>,
    tray: TrayIcon,
    board_item: MenuItem,
    notch_item: MenuItem,
    quit_item: MenuItem,
    signature: Vec<(i64, u64)>,
    hidden: Vec<(i64, u64)>,
    forced: bool,
    menu_events: Receiver<MenuEvent>,
}

impl NativeDesktop {
    pub fn new(context: egui::Context) -> Result<Self> {
        let mtm = MainThreadMarker::new().ok_or("Desktop must start on the main thread")?;
        let allocated = PanelActions::alloc(mtm).set_ivars(ActionState {
            actions: RefCell::new(Vec::new()),
            context: context.clone(),
        });
        let actions = unsafe { msg_send![super(allocated), init] };
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect(0.0, 0.0, 600.0, 420.0),
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe {
            panel.setReleasedWhenClosed(false);
        }
        panel.setBackgroundColor(Some(&color(20, 20, 20)));
        panel.setFloatingPanel(true);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setHidesOnDeactivate(false);
        panel.setLevel(25);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary,
        );
        let menu = Menu::new();
        let board_item = MenuItem::new("Open Cove board", true, None);
        let notch_item = MenuItem::new("Show / hide notch", true, None);
        let quit_item = MenuItem::new("Quit Cove", true, None);
        menu.append_items(&[&board_item, &notch_item, &quit_item])?;
        let image = eframe::icon_data::from_png_bytes(super::branding::MENU_ICON)?;
        let icon = Icon::from_rgba_with_scale(image.rgba, image.width, image.height, 2.0)?;
        let tray = TrayIconBuilder::new()
            .with_icon_templated(icon)
            .with_menu(Box::new(menu))
            .with_tooltip("Cove · agent conversations")
            .build()?;
        let (sender, menu_events) = mpsc::channel();
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            let _ = sender.send(event);
            context.request_repaint();
        })));
        Ok(Self {
            panel,
            actions,
            tray,
            board_item,
            notch_item,
            quit_item,
            signature: Vec::new(),
            hidden: Vec::new(),
            forced: false,
            menu_events,
        })
    }

    pub fn drain_actions(&mut self) -> Vec<NativeAction> {
        let mut actions = std::mem::take(&mut *self.actions.ivars().actions.borrow_mut());
        while let Ok(event) = self.menu_events.try_recv() {
            if event.id == *self.board_item.id() {
                actions.push(NativeAction::Board);
            }
            if event.id == *self.notch_item.id() {
                actions.push(NativeAction::Notch);
            }
            if event.id == *self.quit_item.id() {
                actions.push(NativeAction::Quit);
            }
        }
        if actions.iter().any(|a| matches!(a, NativeAction::Hide)) {
            self.hidden = self.signature.clone();
        }
        actions
    }

    pub fn is_visible(&self) -> bool {
        self.panel.isVisible()
    }

    pub fn dismiss(&mut self) {
        self.hidden = self.signature.clone();
        self.panel.orderOut(None);
    }

    pub fn update(&mut self, tickets: &[Ticket], forced: bool, enabled: bool) {
        let mtm = self.actions.mtm();
        let mut tickets: Vec<&Ticket> = tickets.iter().collect();
        tickets.sort_by_key(|t| {
            (
                t.column() != Column::NeedsYou,
                std::cmp::Reverse(t.occurred_at()),
            )
        });
        let signature: Vec<_> = tickets
            .iter()
            .map(|t| (t.number, t.attention_at()))
            .collect();
        let changed = signature != self.signature || forced != self.forced;
        self.tray.set_title(Some(if tickets.is_empty() {
            String::new()
        } else {
            format!("{:02}", tickets.len())
        }));
        self.signature = signature;
        self.forced = forced;
        if !forced && (!enabled || tickets.is_empty() || self.signature == self.hidden) {
            self.panel.orderOut(None);
            return;
        }
        let screen = NSScreen::mainScreen(mtm).or_else(|| NSScreen::screens(mtm).firstObject());
        let Some(screen) = screen else { return };
        let visible = screen.visibleFrame();
        let width = 600.0_f64.min(visible.size.width - 32.0);
        let count = tickets.len().min(3);
        let height = if count == 0 {
            180.0
        } else {
            80.0 + count as f64 * 168.0 + 34.0
        };
        self.panel.setFrame_display(
            rect(
                visible.origin.x + (visible.size.width - width) / 2.0,
                visible.origin.y + visible.size.height - height,
                width,
                height,
            ),
            true,
        );
        if changed || self.panel.contentView().is_none() {
            let view = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, width, height));
            if let Some(image) =
                NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(super::branding::MARK))
            {
                let mark = NSImageView::imageViewWithImage(&image, mtm);
                mark.setFrame(rect(26.0, height - 50.0, 26.0, 23.1));
                view.addSubview(&mark);
            }
            label(
                &view,
                "COVE.",
                rect(64.0, height - 56.0, 150.0, 36.0),
                30.0,
                color(255, 255, 255),
                false,
                mtm,
            );
            button(
                &view,
                &format!("{:02} WAITING", tickets.len()),
                rect(width - 172.0, height - 51.0, 145.0, 28.0),
                -1,
                true,
                &self.actions,
                mtm,
            );
            if count == 0 {
                label(
                    &view,
                    "ALL CLEAR / Nothing needs your attention.",
                    rect(27.0, 60.0, width - 54.0, 28.0),
                    13.0,
                    color(157, 199, 255),
                    true,
                    mtm,
                );
            }
            for (index, ticket) in tickets.iter().take(3).enumerate() {
                let y = height - 80.0 - (index + 1) as f64 * 168.0 + 12.0;
                let box_view = NSBox::new(mtm);
                box_view.setFrame(rect(24.0, y, width - 48.0, 156.0));
                box_view.setBoxType(NSBoxType::Custom);
                box_view.setTitlePosition(NSTitlePosition::NoTitle);
                box_view.setBorderWidth(0.0);
                box_view.setFillColor(&color(38, 38, 38));
                view.addSubview(&box_view);
                let left = 42.0;
                label(
                    &view,
                    &format!(
                        "{} · #{:04} · {}",
                        ticket.integration().label(),
                        ticket.number,
                        super::desktop::age(ticket.occurred_at())
                    ),
                    rect(left, y + 118.0, width - 84.0, 20.0),
                    11.0,
                    color(157, 199, 255),
                    true,
                    mtm,
                );
                label(
                    &view,
                    ticket.title(),
                    rect(left, y + 78.0, width - 84.0, 35.0),
                    19.0,
                    color(255, 255, 255),
                    false,
                    mtm,
                );
                label(
                    &view,
                    ticket.reason(),
                    rect(left, y + 52.0, width - 84.0, 23.0),
                    13.0,
                    color(171, 176, 171),
                    false,
                    mtm,
                );
                let open_label = if ticket.integration() != crate::domain::ticket::Harness::Cairn {
                    "COPY RESUME >".into()
                } else {
                    format!("OPEN IN {} >", ticket.integration().label())
                };
                button(
                    &view,
                    &open_label,
                    rect(left, y + 12.0, 220.0, 30.0),
                    ticket.number as isize * 2,
                    true,
                    &self.actions,
                    mtm,
                );
                button(
                    &view,
                    "LATER",
                    rect(width - 142.0, y + 12.0, 94.0, 30.0),
                    ticket.number as isize * 2 + 1,
                    false,
                    &self.actions,
                    mtm,
                );
            }
            button(
                &view,
                "OPEN BOARD >",
                rect(24.0, 8.0, 156.0, 26.0),
                -1,
                false,
                &self.actions,
                mtm,
            );
            button(
                &view,
                "HIDE",
                rect(width - 100.0, 8.0, 76.0, 26.0),
                -2,
                false,
                &self.actions,
                mtm,
            );
            self.panel.setContentView(Some(&view));
        }
        self.panel.orderFrontRegardless();
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}
fn color(r: u8, g: u8, b: u8) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(
        r as f64 / 255.0,
        g as f64 / 255.0,
        b as f64 / 255.0,
        1.0,
    )
}

fn label(
    view: &NSView,
    text: &str,
    frame: NSRect,
    size: f64,
    text_color: Retained<NSColor>,
    mono: bool,
    mtm: MainThreadMarker,
) {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFrame(frame);
    label.setTextColor(Some(&text_color));
    let font = if mono {
        mono_font(size)
    } else {
        NSFont::boldSystemFontOfSize(size)
    };
    label.setFont(Some(&font));
    label.setMaximumNumberOfLines(1);
    view.addSubview(&label);
}

fn button(
    view: &NSView,
    text: &str,
    frame: NSRect,
    tag: isize,
    primary: bool,
    target: &PanelActions,
    mtm: MainThreadMarker,
) {
    let background = NSBox::new(mtm);
    background.setFrame(frame);
    background.setBoxType(NSBoxType::Custom);
    background.setTitlePosition(NSTitlePosition::NoTitle);
    background.setBorderWidth(0.0);
    let fill = if primary {
        color(157, 199, 255)
    } else {
        color(55, 55, 55)
    };
    background.setFillColor(&fill);
    view.addSubview(&background);
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(text),
            Some(target),
            Some(sel!(performAction:)),
            mtm,
        )
    };
    button.setFrame(frame);
    button.setTag(tag);
    button.setBordered(false);
    button.setFont(Some(&mono_font(11.0)));
    let tint = if primary {
        color(20, 20, 20)
    } else {
        color(255, 255, 255)
    };
    button.setContentTintColor(Some(&tint));
    view.addSubview(&button);
}

fn mono_font(size: f64) -> Retained<NSFont> {
    NSFont::fontWithName_size(&NSString::from_str("Menlo-Regular"), size)
        .unwrap_or_else(|| NSFont::systemFontOfSize(size))
}

pub fn copy_text(value: &str) {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    pasteboard.setString_forType(&NSString::from_str(value), unsafe {
        NSPasteboardTypeString
    });
}

pub fn open_url(value: &str) -> Result<()> {
    let url =
        NSURL::URLWithString(&NSString::from_str(value)).ok_or("Invalid Cairn return link")?;
    if !NSWorkspace::sharedWorkspace().openURL(&url) {
        return Err("Could not open Cairn in your browser".into());
    }
    Ok(())
}
