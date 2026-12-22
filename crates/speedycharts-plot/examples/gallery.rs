//! Writes every example chart to one page: `cargo run -p speedycharts-plot --example gallery -- target/gallery.html`

fn main() -> std::io::Result<()> {
    let to = std::env::args()
        .nth(1)
        .unwrap_or("target/gallery.html".into());
    let theme = std::env::args().nth(2).unwrap_or("dark".into());
    let mut o = String::from(
        "<!doctype html><meta charset=utf-8><title>SpeedyCharts gallery</title><style>body{margin:8px;display:grid;grid-template-columns:repeat(4,1fr);gap:8px;background:#888}svg{width:100%;height:auto}</style>",
    );
    for t in speedycharts_plot::TYPES {
        let mut e = t.example();
        e["theme"] = theme.clone().into();
        if e.get("width").is_none() {
            e["width"] = 640.into();
        }
        if e.get("height").is_none() {
            e["height"] = 400.into();
        }
        match speedycharts_plot::draw(&e) {
            Ok(s) => o += &s.svg(),
            Err(x) => o += &format!("<p>{}: {x}</p>", t.id),
        }
    }
    std::fs::write(&to, o)?;
    println!("{} charts in {to}", speedycharts_plot::TYPES.len());
    Ok(())
}
