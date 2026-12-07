//! A lista de capítulos de uma obra, como o app pega. Uso: `chapters <link da obra>`.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::args().nth(1).expect("informe o link da obra");
    let list = toon_web::catalog::chapter_list(toon_web::catalog::Site::Link, &url).await?;
    println!(
        "{:?} | {} capítulos | idioma {:?}",
        list.title,
        list.chapters.len(),
        list.language
    );
    for c in list.chapters.iter().rev().take(8) {
        println!("  {} {}", c.chapter, c.url);
    }
    Ok(())
}
