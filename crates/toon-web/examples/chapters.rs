//! A lista de capítulos de uma obra, como o app pega. Uso: `chapters <link da obra> [--all]`
//! (`--all` mostra todos, um por linha, como `<número>=<link>`).
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::args().nth(1).expect("informe o link da obra");
    let all = std::env::args().any(|a| a == "--all");
    let list = toon_web::catalog::chapter_list(toon_web::catalog::Site::Link, &url).await?;
    println!(
        "{:?} | {} capítulos | idioma {:?}",
        list.title,
        list.chapters.len(),
        list.language
    );
    if all {
        for c in &list.chapters {
            println!("{}={}", c.chapter, c.url);
        }
    } else {
        for c in list.chapters.iter().rev().take(8) {
            println!("  {} {}", c.chapter, c.url);
        }
    }
    Ok(())
}
