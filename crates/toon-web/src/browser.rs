//! O navegador que o app controla para ler os sites: o Edge (ou o Chrome) do próprio PC, com um perfil
//! só do app, onde ficam os cookies e as verificações já passadas. A janela fica fora da tela; uma
//! verificação que precisa da pessoa é avisada e resolvida pelo celular ou, se ela pedir, na tela do
//! PC (`challenge`).

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use chromiumoxide::cdp::browser_protocol::browser::{
    Bounds, GetWindowForTargetParams, SetWindowBoundsParams, WindowState,
};
use chromiumoxide::cdp::browser_protocol::target::{CloseTargetParams, GetTargetsParams, TargetId};
use chromiumoxide::cdp::js_protocol::runtime::EvaluateParams;
use chromiumoxide::{Browser, Page};
use futures::StreamExt;
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;
use toon_core::paths::browser_profile_dir;

const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// Uma verificação que ainda está na tela depois disso precisa da pessoa.
pub const CHALLENGE_SHOW_AFTER: Duration = Duration::from_secs(6);
/// Tempo para a pessoa ver o aviso e resolver, no celular ou no PC.
pub const CHALLENGE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const OFF_SCREEN: i64 = -32_000;

/// O navegador conectado; refeito quando a pessoa fecha o navegador ou ele cai.
static BROWSER: Mutex<Option<std::sync::Arc<Browser>>> = Mutex::const_new(None);
/// Nenhum comando ao navegador espera mais que isso.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(90);

fn executable() -> anyhow::Result<PathBuf> {
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    ];
    candidates
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .ok_or_else(|| anyhow!("Não achei o Edge nem o Chrome neste PC."))
}

async fn browser() -> anyhow::Result<std::sync::Arc<Browser>> {
    let mut slot = BROWSER.lock().await;
    if let Some(b) = slot.as_ref()
        && tokio::time::timeout(Duration::from_secs(3), b.version())
            .await
            .is_ok_and(|r| r.is_ok())
    {
        return Ok(b.clone());
    }
    let b = std::sync::Arc::new(connect().await?);
    // O navegador continua aberto quando o app fecha: as abas da vez anterior (uma verificação que
    // ninguém resolveu, um capítulo pela metade) ficariam abertas para sempre, voltando ao site.
    static FIRST: std::sync::Once = std::sync::Once::new();
    let mut first = false;
    FIRST.call_once(|| first = true);
    if first {
        close_leftovers(&b).await;
    }
    close_popups(b.clone()).await;
    crate::taskbar::keep_hidden();
    *slot = Some(b.clone());
    Ok(b)
}

/// Fecha as abas que sobraram de quando o app estava aberto antes (fica uma em branco, para o
/// navegador não fechar).
async fn close_leftovers(browser: &Browser) {
    let Ok(Ok(targets)) = tokio::time::timeout(
        Duration::from_secs(10),
        browser.execute(GetTargetsParams::default()),
    )
    .await
    else {
        return;
    };
    let mut closed = 0;
    for t in &targets.result.target_infos {
        if t.r#type != "page" || t.url == "about:blank" {
            continue;
        }
        if close_target(browser, t.target_id.clone()).await {
            closed += 1;
        }
    }
    if closed > 0 {
        tracing::info!("fechei {closed} abas que sobraram da vez anterior");
    }
}

/// Fecha a aba pelo navegador, sem esperar a página: uma verificação travada não segura o
/// fechamento.
async fn close_target(browser: &Browser, id: TargetId) -> bool {
    tokio::time::timeout(
        Duration::from_secs(10),
        browser.execute(CloseTargetParams::new(id)),
    )
    .await
    .is_ok_and(|r| r.is_ok())
}

/// Janelas que os sites abrem sozinhos (anúncios ao clicar na página) são fechadas na hora: elas
/// apareceriam na tela da pessoa. As de um login esperando a pessoa ficam, fora da tela.
async fn close_popups(browser: std::sync::Arc<Browser>) {
    use chromiumoxide::cdp::browser_protocol::target::{CloseTargetParams, EventTargetCreated};
    let Ok(mut created) = browser.event_listener::<EventTargetCreated>().await else {
        return;
    };
    let weak = std::sync::Arc::downgrade(&browser);
    tokio::spawn(async move {
        while let Some(event) = created.next().await {
            let info = &event.target_info;
            if info.r#type != "page" || info.opener_id.is_none() {
                continue;
            }
            let Some(browser) = weak.upgrade() else {
                break;
            };
            if crate::challenge::login_pending() {
                if let Ok(page) = browser.get_page(info.target_id.clone()).await {
                    let _ = place(&page, OFF_SCREEN, OFF_SCREEN).await;
                }
                continue;
            }
            tracing::info!("janela aberta pelo site fechada: {}", info.url);
            let _ = browser
                .execute(CloseTargetParams::new(info.target_id.clone()))
                .await;
        }
    });
}

/// O endereço de depuração que o navegador anota no perfil quando está aberto.
fn active_port(profile: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    let mut lines = text.lines();
    let port = lines.next()?.trim();
    let path = lines.next()?.trim();
    Some(format!("ws://127.0.0.1:{port}{path}"))
}

async fn attach(ws: &str) -> anyhow::Result<Browser> {
    let (browser, mut handler) = Browser::connect(ws).await?;
    tokio::spawn(async move { while handler.next().await.is_some() {} });
    Ok(browser)
}

/// Abre o navegador do app (ou usa o que já está aberto com o mesmo perfil) e conecta nele.
async fn connect() -> anyhow::Result<Browser> {
    let profile = browser_profile_dir();
    std::fs::create_dir_all(&profile)?;
    if let Some(ws) = active_port(&profile)
        && let Ok(browser) = attach(&ws).await
    {
        return Ok(browser);
    }
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    std::process::Command::new(executable()?)
        .args([
            "--remote-debugging-port=0".to_string(),
            format!("--user-data-dir={}", profile.display()),
            format!("--window-position={OFF_SCREEN},{OFF_SCREEN}"),
            "--window-size=1100,900".into(),
            // Janela fora da tela conta como coberta; sem isso os leitores param de carregar páginas.
            "--disable-backgrounding-occluded-windows".into(),
            "--disable-renderer-backgrounding".into(),
            "--disable-background-timer-throttling".into(),
            "--mute-audio".into(),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "about:blank".into(),
        ])
        .spawn()
        .context("abrindo o navegador")?;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Some(ws) = active_port(&profile)
            && let Ok(browser) = attach(&ws).await
        {
            return Ok(browser);
        }
    }
    bail!("O navegador não abriu a porta de controle.")
}

/// Põe a janela da aba nessa posição da tela (fora dela, para esconder).
pub(crate) async fn place(page: &Page, left: i64, top: i64) -> anyhow::Result<()> {
    let window = page
        .execute(GetWindowForTargetParams::default())
        .await?
        .result
        .window_id;
    let bounds = Bounds::builder()
        .left(left)
        .top(top)
        .window_state(WindowState::Normal)
        .build();
    page.execute(SetWindowBoundsParams::new(window, bounds))
        .await?;
    if left == OFF_SCREEN {
        crate::taskbar::hide_offscreen();
    } else {
        crate::taskbar::show_at(left);
    }
    Ok(())
}

/// Uma aba do navegador do app, fechada ao sair de escopo.
pub struct Tab {
    pub page: Page,
    shown: bool,
}

impl Tab {
    pub async fn new() -> anyhow::Result<Tab> {
        let page = tokio::time::timeout(COMMAND_TIMEOUT, browser().await?.new_page("about:blank"))
            .await
            .map_err(|_| anyhow!("O navegador não respondeu."))??;
        Ok(Tab { page, shown: false })
    }

    /// Abre o endereço e espera a página carregar (até um minuto; páginas que nunca terminam de
    /// carregar anúncios seguem do jeito que estiverem).
    pub async fn open(&self, url: &str) -> anyhow::Result<()> {
        match tokio::time::timeout(LOAD_TIMEOUT, self.page.goto(url)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(err)) => bail!("Não foi possível abrir o link ({err})."),
            Err(_) => {
                if self
                    .eval::<bool>("document.readyState !== 'loading'")
                    .await
                    .unwrap_or(false)
                {
                    Ok(())
                } else {
                    bail!("O site demorou demais para abrir.")
                }
            }
        }
    }

    /// Roda JavaScript na página e devolve o valor (promessas são esperadas).
    pub async fn eval<T: DeserializeOwned>(&self, js: &str) -> anyhow::Result<T> {
        let params = EvaluateParams::builder()
            .expression(js)
            .await_promise(true)
            .return_by_value(true)
            .build()
            .map_err(|e| anyhow!(e))?;
        let result = tokio::time::timeout(COMMAND_TIMEOUT, self.page.evaluate(params))
            .await
            .map_err(|_| anyhow!("A página não respondeu."))??;
        Ok(result.into_value()?)
    }

    pub async fn url(&self) -> String {
        self.page.url().await.ok().flatten().unwrap_or_default()
    }

    /// Se a página é uma verificação de robô ("Just a moment…", "Um momento…") em vez do site.
    pub async fn is_challenged(&self) -> bool {
        self.eval::<bool>(
            r"/just a moment|um momento|attention required|verify you are human|checking your browser|verificação de segurança/i.test(document.title + ' ' + (document.body?.innerText ?? '').slice(0, 400))",
        )
        .await
        .unwrap_or(false)
    }

    /// Se o Cloudflare bloqueou o acesso ("Sorry, you have been blocked"). Isso não é uma
    /// verificação: não tem o que clicar, só esperar o bloqueio passar.
    pub async fn is_blocked(&self) -> bool {
        self.eval::<bool>(
            r"/you have been blocked|you are unable to access|você foi bloqueado/i.test((document.body?.innerText ?? '').slice(0, 400))",
        )
        .await
        .unwrap_or(false)
    }

    async fn place(&self, left: i64, top: i64) -> anyhow::Result<()> {
        place(&self.page, left, top).await
    }

    /// Traz a janela para a tela, para a pessoa passar uma verificação ou entrar na conta.
    pub async fn show(&mut self) {
        if !self.shown && self.place(120, 80).await.is_ok() {
            self.shown = true;
            let _ = self.page.bring_to_front().await;
        }
    }

    pub async fn hide(&mut self) {
        if self.shown && self.place(OFF_SCREEN, OFF_SCREEN).await.is_ok() {
            self.shown = false;
        }
    }

    /// Espera a verificação do site passar. As que passam sozinhas somem em segundos; as outras (a
    /// caixa do Cloudflare) viram um aviso, e a pessoa resolve pelo celular ou pela tela do PC, por
    /// até cinco minutos. A janela não aparece sozinha, para não atrapalhar o que a pessoa faz.
    pub async fn pass_challenge(&mut self, on_shown: impl Fn()) -> anyhow::Result<()> {
        let started = std::time::Instant::now();
        let mut waited = false;
        let mut pending: Option<String> = None;
        let result = loop {
            if self.is_blocked().await {
                break Err(anyhow!(
                    "O site bloqueou o acesso deste PC por um tempo. Tente de novo mais tarde."
                ));
            }
            if !self.is_challenged().await {
                break Ok(());
            }
            waited = true;
            if pending.is_none() && started.elapsed() > CHALLENGE_SHOW_AFTER {
                pending = Some(crate::challenge::add(
                    self.page.clone(),
                    &self.url().await,
                    "robot",
                ));
                on_shown();
            }
            if started.elapsed() > CHALLENGE_TIMEOUT {
                break Err(anyhow!(
                    "O site pediu uma verificação que não foi concluída."
                ));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        };
        if let Some(id) = pending
            && crate::challenge::finish(&id)
        {
            let _ = self.place(OFF_SCREEN, OFF_SCREEN).await;
        }
        result?;
        // A página do site carrega depois da verificação.
        if waited {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        Ok(())
    }

    /// O site mandou para o login e não há conta guardada: avisa (no Windows e no celular) e espera a
    /// pessoa entrar, pelo celular ou pela tela do PC, por até cinco minutos. `true` quando entrou.
    pub async fn wait_for_login(&mut self) -> anyhow::Result<bool> {
        if !crate::logins::on_login_page(&self.url().await) {
            return Ok(false);
        }
        let id = crate::challenge::add(self.page.clone(), &self.url().await, "login");
        let started = std::time::Instant::now();
        let mut passed = false;
        while started.elapsed() < CHALLENGE_TIMEOUT {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if !crate::logins::on_login_page(&self.url().await) {
                passed = true;
                break;
            }
        }
        if crate::challenge::finish(&id) {
            let _ = self.place(OFF_SCREEN, OFF_SCREEN).await;
        }
        if !passed {
            bail!("O site pediu login e ninguém entrou na conta.");
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        Ok(true)
    }

    /// Os cookies que o site tem nesta aba, como um cabeçalho `Cookie` para o endereço.
    pub async fn cookie_header(&self, url: &str) -> String {
        let Ok(target) = url::Url::parse(url) else {
            return String::new();
        };
        let host = target.host_str().unwrap_or("").to_string();
        let cookies = self.page.get_cookies().await.unwrap_or_default();
        cookies
            .iter()
            .filter(|c| {
                let domain = c.domain.trim_start_matches('.');
                host == domain || host.ends_with(&format!(".{domain}"))
            })
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub async fn user_agent(&self) -> String {
        self.eval::<String>("navigator.userAgent")
            .await
            .unwrap_or_default()
    }

    /// Força o desenho de um quadro: leitores que carregam imagens ao aparecer na tela esperam um.
    pub async fn frame(&self) {
        let _ = self
            .page
            .screenshot(chromiumoxide::page::ScreenshotParams::builder().build())
            .await;
    }

    /// Mostra o site para a pessoa entrar na conta; volta quando ela fecha a aba ou passa o tempo.
    pub async fn login_window(url: &str) -> anyhow::Result<()> {
        let mut tab = Tab::new().await?;
        tab.open(url).await?;
        tab.show().await;
        let deadline = std::time::Instant::now() + Duration::from_secs(600);
        while std::time::Instant::now() < deadline {
            if tab.page.url().await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        tab.hide().await;
        Ok(())
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        let id = self.page.target_id().clone();
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        runtime.spawn(async move {
            match browser().await {
                Ok(b) if close_target(&b, id.clone()).await => {}
                _ => tracing::warn!("não consegui fechar a aba {id:?}"),
            }
        });
    }
}
