//! Tenta a entrada automática num site (com a conta de site-logins.env, que não é mostrada) e diz
//! onde a página parou. Uso: `login <link de uma página que pede login>`.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::args().nth(1).expect("informe o link");
    let mut tab = toon_web::browser::Tab::new().await?;
    tab.open(&url).await?;
    tab.pass_challenge(|| println!("verificação pendente"))
        .await?;
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    println!("antes: {}", tab.url().await);
    let form: String = tab
        .eval("JSON.stringify([...document.querySelectorAll('input')].map(i => [i.type, i.name || i.id, i.placeholder].join(':')).concat([...document.querySelectorAll('button')].map(b => 'button:' + b.innerText.trim().slice(0,30))))")
        .await?;
    println!("campos: {form}");
    let ok = toon_web::logins::sign_in_if_asked(&tab, &url).await;
    println!("entrou: {ok}; depois: {}", tab.url().await);
    let text: String = tab.eval("document.body.innerText.slice(0, 300)").await?;
    println!("texto: {}", text.replace('\n', " | "));
    Ok(())
}
