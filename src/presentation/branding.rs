use crate::Result;
use eframe::egui;

pub(super) const MARK: &[u8] = include_bytes!("../../assets/cove-mark.png");
pub(super) const APP_ICON: &[u8] = include_bytes!("../../assets/Cove.png");
pub(super) const MENU_ICON: &[u8] = include_bytes!("../../assets/menu-bar.png");
pub(super) const DISPLAY_FONT: &[u8] = include_bytes!("../../assets/fonts/ChakraPetch-Bold.ttf");
pub(super) const BODY_FONT: &[u8] = include_bytes!("../../assets/fonts/Inter.ttf");
pub(super) const MONO_FONT: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono.ttf");

pub(super) fn chamfer(rect: egui::Rect) -> Vec<egui::Pos2> {
    vec![
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom() - egui::vec2(0.0, 10.0),
        rect.right_bottom() - egui::vec2(10.0, 0.0),
        rect.left_bottom(),
    ]
}

pub(super) fn texture(ctx: &egui::Context) -> Result<egui::TextureHandle> {
    let image = eframe::icon_data::from_png_bytes(MARK)?;
    Ok(ctx.load_texture(
        "cove-mark",
        egui::ColorImage::from_rgba_unmultiplied(
            [image.width as usize, image.height as usize],
            &image.rgba,
        ),
        egui::TextureOptions::LINEAR,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_logo_has_the_reference_notch_and_low_rectangular_opening() {
        let image = eframe::icon_data::from_png_bytes(MARK).unwrap();
        assert_eq!((image.width, image.height), (144, 144));
        let alpha = |x, y| image.rgba[((y * image.width + x) * 4 + 3) as usize];
        assert_eq!(alpha(72, 26), 0);
        assert_eq!(alpha(20, 26), 255);
        assert_eq!(alpha(72, 50), 255);
        assert_eq!(alpha(72, 84), 0);
        assert_eq!(alpha(72, 114), 255);
        assert_eq!(alpha(72, 130), 0);
        let menu = eframe::icon_data::from_png_bytes(MENU_ICON).unwrap();
        assert_eq!((menu.width, menu.height), (44, 36));
        let app = eframe::icon_data::from_png_bytes(APP_ICON).unwrap();
        assert_eq!((app.width, app.height), (1024, 1024));
        assert_eq!(app.rgba[3], 0);
        for (x, y) in [(250, 300), (774, 300), (512, 450)] {
            let offset = ((y * app.width + x) * 4) as usize;
            assert_eq!(&app.rgba[offset..offset + 4], &[156, 201, 255, 255]);
        }
    }
}
