use image::ImageFormat;
use std::io::Cursor;

#[test]
fn process_icons_and_clipboard_png_work_without_avif_encoder() {
    assert!(!ImageFormat::Avif.writing_enabled());
    for format in [
        ImageFormat::Jpeg,
        ImageFormat::Gif,
        ImageFormat::Bmp,
        ImageFormat::WebP,
        ImageFormat::Tiff,
    ] {
        assert!(format.reading_enabled(), "{format:?}");
    }
    let icon = image::load_from_memory_with_format(
        include_bytes!("../assets/omnitrigger.ico"),
        ImageFormat::Ico,
    )
    .unwrap();
    let mut png = Cursor::new(Vec::new());
    icon.write_to(&mut png, ImageFormat::Png).unwrap();
    let decoded = image::load_from_memory(png.get_ref()).unwrap();
    assert_eq!(decoded.into_rgba8(), icon.into_rgba8());
}
