//! Render an SVG logo to PNG.
//!   cargo run --example render_icon                       # assets/logo.svg -> assets/icon.png
//!   cargo run --example render_icon -- in.svg out.png 512 # custom paths and size
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let input = args.first().map(String::as_str).unwrap_or("assets/logo.svg");
    let output = args.get(1).map(String::as_str).unwrap_or("assets/icon.png");
    let size: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1024);
    let svg = std::fs::read(input).expect("read svg");
    let tree = resvg::usvg::Tree::from_data(&svg, &resvg::usvg::Options::default()).expect("parse svg");
    let scale = size as f32 / tree.size().width();
    let h = (tree.size().height() * scale).round() as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, h).expect("pixmap");
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.save_png(output).expect("write png");
    println!("wrote {output} ({size}x{size})");
}
