//! Põe capítulos na fila do app, como o celular põe. Uso:
//! `queue <obra> <site> <perfil> <capítulo>=<link> [...]` (perfil "local" é o modelo deste PC).
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [work, site, profile, rest @ ..] = args.as_slice() else {
        anyhow::bail!("uso: queue <obra> <site> <perfil> <capítulo>=<link>...");
    };
    let chapters: Vec<toon_core::jobs::BatchChapter> = rest
        .iter()
        .filter_map(|a| a.split_once('='))
        .filter_map(|(n, url)| {
            Some(toon_core::jobs::BatchChapter {
                chapter: n.parse().ok()?,
                url: url.to_string(),
            })
        })
        .collect();
    let mut options = serde_json::Map::new();
    options.insert("activeProfileId".into(), profile.clone().into());
    let queue = toon_core::jobs::add_batch(work, site, &chapters, false, "PC", Some(options))?;
    for j in queue
        .jobs
        .iter()
        .filter(|j| j.name.contains(work.as_str()))
        .rev()
        .take(chapters.len())
    {
        println!("{} {:?}", j.name, j.status);
    }
    Ok(())
}
