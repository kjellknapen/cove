use super::{
    island::{Island, IslandMode},
    vale::Bridge,
};
use crate::{
    Result,
    domain::ticket::{Column, Ticket},
};
use eframe::egui;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSBezierPath, NSBox, NSBoxType, NSButton,
    NSColor, NSFont, NSImage, NSImageView, NSPanel, NSPasteboard, NSPasteboardTypeString, NSScreen,
    NSTextField, NSTitlePosition, NSView, NSWindowCollectionBehavior, NSWindowStyleMask,
    NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSData, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use std::{
    cell::RefCell,
    ffi::c_void,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGDataProviderCreateWithCFData(data: *const c_void) -> *const c_void;
    fn CGFontCreateWithDataProvider(provider: *const c_void) -> *const c_void;
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontManagerRegisterGraphicsFont(font: *const c_void, error: *mut *const c_void) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: *const c_void);
}

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Retained<NSColor>]
    struct ButtonBackground;

    impl ButtonBackground {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            let points = super::branding::chamfer(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(bounds.size.width as f32, bounds.size.height as f32),
            ));
            let path = NSBezierPath::bezierPath();
            for (index, point) in points.iter().enumerate() {
                let point = NSPoint::new(point.x as f64, bounds.size.height - point.y as f64);
                if index == 0 {
                    path.moveToPoint(point);
                } else {
                    path.lineToPoint(point);
                }
            }
            path.closePath();
            self.ivars().setFill();
            path.fill();
        }
    }
);

#[derive(Clone, Copy)]
pub enum NativeAction {
    Board,
    Notch,
    Expand,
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
                -3 => NativeAction::Expand,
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
    menu: Menu,
    bridge: Option<Bridge>,
    board_item: MenuItem,
    notch_item: MenuItem,
    quit_item: MenuItem,
    signature: Vec<(i64, u64)>,
    island: Island,
    mode: IslandMode,
    target: Option<NSRect>,
    transition: Option<PanelTransition>,
    menu_events: Receiver<MenuEvent>,
}

impl NativeDesktop {
    pub fn new(context: egui::Context, integrate_vale: bool) -> Result<Self> {
        let mtm = MainThreadMarker::new().ok_or("Desktop must start on the main thread")?;
        if let Err(error) = register_fonts() {
            eprintln!("Cove fonts: {error}");
        }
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
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setOpaque(false);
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
            .with_menu(Box::new(menu.clone()))
            .with_tooltip("Cove · agent conversations")
            .build()?;
        let (sender, menu_events) = mpsc::channel();
        let bridge = if integrate_vale {
            Bridge::new("cove", context.clone())
                .map_err(|error| eprintln!("Vale bridge: {error}"))
                .ok()
        } else {
            None
        };
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            let _ = sender.send(event);
            context.request_repaint();
        })));
        Ok(Self {
            panel,
            actions,
            tray,
            menu,
            bridge,
            board_item,
            notch_item,
            quit_item,
            signature: Vec::new(),
            island: Island::default(),
            mode: IslandMode::Hidden,
            target: None,
            transition: None,
            menu_events,
        })
    }

    pub fn drain_actions(&mut self) -> Vec<NativeAction> {
        let mut actions = std::mem::take(&mut *self.actions.ivars().actions.borrow_mut());
        let mut events = self.bridge.as_mut().map_or_else(Vec::new, |bridge| {
            bridge.poll(
                &self.menu,
                if self.signature.is_empty() {
                    String::new()
                } else {
                    format!("{:02}", self.signature.len())
                },
                &self.tray,
            )
        });
        events.extend(self.menu_events.try_iter().map(|event| event.id));
        for id in events {
            if id == *self.board_item.id() {
                actions.push(NativeAction::Board);
            }
            if id == *self.notch_item.id() {
                actions.push(NativeAction::Notch);
            }
            if id == *self.quit_item.id() {
                actions.push(NativeAction::Quit);
            }
        }
        if actions.iter().any(|a| matches!(a, NativeAction::Hide)) {
            self.island.dismiss();
        }
        actions
    }

    pub fn is_expanded(&self) -> bool {
        self.mode == IslandMode::Expanded
    }

    pub fn dismiss(&mut self) {
        self.island.dismiss();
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
        let now = Instant::now();
        let mode = self.island.update(&tickets, forced, enabled, now);
        let signature: Vec<_> = tickets
            .iter()
            .map(|t| (t.number, t.attention_at()))
            .collect();
        let changed = signature != self.signature || mode != self.mode;
        if signature != self.signature {
            self.tray.set_title(Some(if tickets.is_empty() {
                String::new()
            } else {
                format!("{:02}", tickets.len())
            }));
        }
        self.signature = signature;
        self.mode = mode;
        if mode == IslandMode::Hidden {
            self.animate(None, now);
            return;
        }
        let screen = NSScreen::mainScreen(mtm).or_else(|| NSScreen::screens(mtm).firstObject());
        let Some(screen) = screen else { return };
        let visible = screen.visibleFrame();
        let count = tickets.len().min(3);
        let (width, height) = match mode {
            IslandMode::Compact => (360.0_f64, 52.0),
            IslandMode::Notification(_) => (440.0_f64, 138.0),
            _ => (
                600.0_f64,
                if count == 0 {
                    180.0
                } else {
                    114.0 + count as f64 * 168.0
                },
            ),
        };
        let width = width.min(visible.size.width - 32.0);
        let frame = rect(
            visible.origin.x + (visible.size.width - width) / 2.0,
            visible.origin.y + visible.size.height - height,
            width,
            height,
        );
        if changed || self.target != Some(frame) || self.panel.contentView().is_none() {
            let view = island_view(width, height, mtm);
            if mode == IslandMode::Expanded {
                if let Some(image) = NSImage::initWithData(
                    NSImage::alloc(),
                    &NSData::with_bytes(super::branding::MARK),
                ) {
                    let mark = NSImageView::imageViewWithImage(&image, mtm);
                    mark.setFrame(rect(22.0, height - 56.0, 34.67, 34.67));
                    view.addSubview(&mark);
                }
                let wordmark = label(
                    &view,
                    "COVE",
                    rect(64.0, height - 56.0, 150.0, 36.0),
                    30.0,
                    color(255, 255, 255),
                    false,
                    mtm,
                );
                wordmark.setFont(Some(&font("ChakraPetch-Bold", 30.0)));
                wordmark.sizeToFit();
                let wordmark_frame = wordmark.frame();
                let square = NSBox::new(mtm);
                square.setFrame(rect(
                    wordmark_frame.origin.x + wordmark_frame.size.width + 2.1,
                    height - 48.0,
                    5.1,
                    5.1,
                ));
                square.setBoxType(NSBoxType::Custom);
                square.setTitlePosition(NSTitlePosition::NoTitle);
                square.setBorderWidth(0.0);
                square.setFillColor(&color(156, 201, 255));
                view.addSubview(&square);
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
                        color(156, 201, 255),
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
                        color(156, 201, 255),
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
                        color(168, 173, 169),
                        false,
                        mtm,
                    );
                    let open_label =
                        if ticket.integration() != crate::domain::ticket::Harness::Cairn {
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
            } else if let IslandMode::Notification(number) = mode {
                if let Some(ticket) = tickets.iter().find(|t| t.number == number) {
                    label(
                        &view,
                        &format!(
                            "{} · {}",
                            ticket.integration().label(),
                            if ticket.column() == Column::NeedsYou {
                                "NEEDS YOU"
                            } else {
                                "RESPONSE READY"
                            }
                        ),
                        rect(22.0, height - 33.0, width - 110.0, 18.0),
                        11.0,
                        color(156, 201, 255),
                        true,
                        mtm,
                    );
                    label(
                        &view,
                        ticket.title(),
                        rect(22.0, 61.0, width - 44.0, 32.0),
                        19.0,
                        color(255, 255, 255),
                        false,
                        mtm,
                    );
                    let open_label =
                        if ticket.integration() == crate::domain::ticket::Harness::Cairn {
                            "OPEN IN CAIRN >"
                        } else {
                            "COPY RESUME >"
                        };
                    button(
                        &view,
                        open_label,
                        rect(22.0, 18.0, 194.0, 28.0),
                        number as isize * 2,
                        true,
                        &self.actions,
                        mtm,
                    );
                    button(
                        &view,
                        "DETAILS >",
                        rect(width - 144.0, 18.0, 122.0, 28.0),
                        -3,
                        false,
                        &self.actions,
                        mtm,
                    );
                    button(
                        &view,
                        "HIDE",
                        rect(width - 78.0, height - 36.0, 56.0, 24.0),
                        -2,
                        false,
                        &self.actions,
                        mtm,
                    );
                }
            } else {
                let waiting = tickets
                    .iter()
                    .filter(|t| t.column() == Column::NeedsYou)
                    .count();
                button(
                    &view,
                    &format!("COVE  /  {waiting:02} NEED YOU  >"),
                    rect(8.0, 8.0, width - 16.0, height - 16.0),
                    -3,
                    false,
                    &self.actions,
                    mtm,
                );
            }
            self.panel.setContentView(Some(&view));
        }
        self.animate(Some(frame), now);
    }

    fn animate(&mut self, target: Option<NSRect>, now: Instant) {
        if self.target != target {
            let mut from = self.panel.frame();
            let from_alpha = if self.panel.isVisible() {
                self.panel.alphaValue()
            } else {
                from = target.unwrap_or(from);
                from.origin.y += 12.0;
                0.0
            };
            let mut to = target.unwrap_or(from);
            if target.is_none() {
                to.origin.y += 12.0;
            }
            self.transition = Some(PanelTransition {
                from,
                to,
                from_alpha,
                to_alpha: if target.is_some() { 1.0 } else { 0.0 },
                started: now,
            });
            self.target = target;
        }
        if let Some(transition) = &self.transition {
            let progress =
                if NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
                    1.0
                } else {
                    (now.duration_since(transition.started).as_secs_f64() / 0.24).min(1.0)
                };
            let (frame, alpha) = transition.sample(progress);
            self.panel.setFrame_display(frame, true);
            self.panel.setAlphaValue(alpha);
            if progress < 1.0 {
                self.actions
                    .ivars()
                    .context
                    .request_repaint_after(Duration::from_millis(16));
            } else {
                self.transition = None;
            }
        }
        if target.is_some() || self.transition.is_some() {
            if !self.panel.isVisible() {
                self.panel.orderFrontRegardless();
            }
        } else {
            self.panel.orderOut(None);
        }
    }
}

struct PanelTransition {
    from: NSRect,
    to: NSRect,
    from_alpha: f64,
    to_alpha: f64,
    started: Instant,
}

impl PanelTransition {
    fn sample(&self, progress: f64) -> (NSRect, f64) {
        let eased = 1.0 - (1.0 - progress).powi(3);
        let blend = |from: f64, to: f64| from + (to - from) * eased;
        (
            rect(
                blend(self.from.origin.x, self.to.origin.x),
                blend(self.from.origin.y, self.to.origin.y),
                blend(self.from.size.width, self.to.size.width),
                blend(self.from.size.height, self.to.size.height),
            ),
            blend(self.from_alpha, self.to_alpha),
        )
    }
}

fn island_view(width: f64, height: f64, mtm: MainThreadMarker) -> Retained<NSView> {
    let view = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, width, height));
    let background = NSBox::new(mtm);
    background.setFrame(rect(0.0, 0.0, width, height));
    background.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    background.setBoxType(NSBoxType::Custom);
    background.setTitlePosition(NSTitlePosition::NoTitle);
    background.setBorderWidth(0.0);
    background.setCornerRadius(24.0);
    background.setFillColor(&color(21, 21, 21));
    view.addSubview(&background);
    let top = NSBox::new(mtm);
    top.setFrame(rect(0.0, height - 24.0, width, 24.0));
    top.setBoxType(NSBoxType::Custom);
    top.setTitlePosition(NSTitlePosition::NoTitle);
    top.setBorderWidth(0.0);
    top.setFillColor(&color(21, 21, 21));
    view.addSubview(&top);
    view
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
) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFrame(frame);
    label.setTextColor(Some(&text_color));
    let font = if mono {
        mono_font(size)
    } else {
        font("Inter-Regular", size)
    };
    label.setFont(Some(&font));
    label.setMaximumNumberOfLines(1);
    view.addSubview(&label);
    label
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
    let fill = if primary {
        color(156, 201, 255)
    } else {
        color(58, 58, 58)
    };
    let background = ButtonBackground::alloc(mtm).set_ivars(fill);
    let background: Retained<ButtonBackground> =
        unsafe { msg_send![super(background), initWithFrame: frame] };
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
        color(21, 21, 21)
    } else {
        color(255, 255, 255)
    };
    button.setContentTintColor(Some(&tint));
    view.addSubview(&button);
}

fn mono_font(size: f64) -> Retained<NSFont> {
    font("JetBrainsMono-Regular", size)
}

fn font(name: &str, size: f64) -> Retained<NSFont> {
    NSFont::fontWithName_size(&NSString::from_str(name), size)
        .unwrap_or_else(|| NSFont::systemFontOfSize(size))
}

fn register_fonts() -> Result<()> {
    for (name, bytes) in [
        ("ChakraPetch-Bold", super::branding::DISPLAY_FONT),
        ("Inter-Regular", super::branding::BODY_FONT),
        ("JetBrainsMono-Regular", super::branding::MONO_FONT),
    ] {
        if NSFont::fontWithName_size(&NSString::from_str(name), 14.0).is_some() {
            continue;
        }
        let data = NSData::with_bytes(bytes);
        unsafe {
            let provider = CGDataProviderCreateWithCFData(Retained::as_ptr(&data).cast());
            if provider.is_null() {
                return Err(format!("Could not load {name}").into());
            }
            let graphics_font = CGFontCreateWithDataProvider(provider);
            CFRelease(provider);
            if graphics_font.is_null() {
                return Err(format!("Invalid font {name}").into());
            }
            let registered = CTFontManagerRegisterGraphicsFont(graphics_font, std::ptr::null_mut());
            CFRelease(graphics_font);
            if !registered {
                return Err(format!("Could not register {name}").into());
            }
        }
        if NSFont::fontWithName_size(&NSString::from_str(name), 14.0).is_none() {
            return Err(format!("Registered font {name} is unavailable").into());
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_typefaces_are_available_to_native_controls() {
        register_fonts().unwrap();
        for name in ["ChakraPetch-Bold", "Inter-Regular", "JetBrainsMono-Regular"] {
            assert!(NSFont::fontWithName_size(&NSString::from_str(name), 14.0).is_some());
        }
    }

    #[test]
    fn panel_transition_reaches_its_target_with_eased_motion_and_opacity() {
        let transition = PanelTransition {
            from: rect(0.0, 0.0, 440.0, 138.0),
            to: rect(40.0, 86.0, 360.0, 52.0),
            from_alpha: 1.0,
            to_alpha: 0.0,
            started: Instant::now(),
        };
        assert_eq!(transition.sample(0.0), (transition.from, 1.0));
        let (frame, alpha) = transition.sample(0.5);
        assert_eq!(frame, rect(35.0, 75.25, 370.0, 62.75));
        assert_eq!(alpha, 0.125);
        assert_eq!(transition.sample(1.0), (transition.to, 0.0));
    }
}
