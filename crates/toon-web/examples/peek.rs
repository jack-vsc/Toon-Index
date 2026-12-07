//! Abre um link no navegador do app e mostra onde parou e os links da página. Uso: `peek <link> [filtro]`.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::args().nth(1).expect("informe o link");
    let filter = std::env::args().nth(2).unwrap_or_default();
    let mut tab = toon_web::browser::Tab::new().await?;
    tab.open(&url).await?;
    tab.pass_challenge(|| println!("verificação pendente"))
        .await?;
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    println!("url: {}", tab.url().await);
    let title: String = tab.eval("document.title").await?;
    println!("título: {title}");
    let links: Vec<(String, String)> = tab
        .eval("[...document.querySelectorAll('a[href]')].map(a => [a.href, (a.innerText||'').trim().slice(0,60)])")
        .await?;
    println!("{} links", links.len());
    for (href, text) in links.iter().filter(|(h, _)| h.contains(&filter)).take(40) {
        println!("  {href} | {text}");
    }
    Ok(())
}
