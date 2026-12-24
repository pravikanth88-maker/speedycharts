//! The indicator table of docs/TECHNICAL_REPORT.md: `cargo run -p speedycharts-ta --example list`.
fn main() {
    println!("| Id | Name | Settings and defaults | Drawn |\n|---|---|---|---|");
    for d in speedycharts_ta::catalog() {
        let p: Vec<String> = d
            .params
            .iter()
            .map(|p| format!("{} = {}", p.name, p.default))
            .collect();
        println!(
            "| `{}` | {} | {} | {} |",
            d.id,
            d.name,
            if p.is_empty() {
                "no parameters".into()
            } else {
                p.join(", ")
            },
            if d.overlay { "over price" } else { "own pane" }
        );
    }
}
