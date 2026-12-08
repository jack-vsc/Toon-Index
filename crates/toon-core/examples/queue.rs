//! Põe capítulos na fila do app, como o celular põe. Uso:
//! `queue <obra> <site> <perfil> <capítulo>=<link> [...]` (perfil "local" é o modelo deste PC;
//! "baixar" só baixa, para sites já em português). Com `@arquivo`, as linhas `<capítulo>=<link>` vêm dele.
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [work, site, profile, rest @ ..] = args.as_slice() else {
        anyhow::bail!("uso: queue <obra> <site> <perfil> <capítulo>=<link>...");
    };
    let lines: Vec<String> = rest
        .iter()
        .flat_map(|a| match a.strip_prefix('@') {
            Some(file) => std::fs::read_to_string(file)
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect(),
            None => vec![a.clone()],
        })
        .collect();
    let chapters: Vec<toon_core::jobs::BatchChapter> = lines
        .iter()
        .filter_map(|a| a.split_once('='))
        .filter_map(|(n, url)| {
            Some(toon_core::jobs::BatchChapter {
                chapter: n.parse().ok()?,
                url: url.to_string(),
            })
        })
        .collect();
    let download = profile == "baixar";
    let options = (!download).then(|| {
        let mut o = serde_json::Map::new();
        o.insert("activeProfileId".into(), profile.clone().into());
        o
    });
    let queue = toon_core::jobs::add_batch(work, site, &chapters, download, "PC", options)?;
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
