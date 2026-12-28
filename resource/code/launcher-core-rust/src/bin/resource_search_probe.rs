//! Real HTTP verification probe for the local resource search.
//!
//! Every remote source is queried for real, one keyword at a time, and the first
//! keyword that returns items is recorded with the title and the link of its
//! first hit. Nothing is synthesised: a source that answers nothing keeps an
//! empty cell, so the report shows the truth for each site instead of a filled
//! table. A link alone is not evidence, which is why the recorded title travels
//! with it.
//!
//! ```text
//! cargo run --bin resource_search_probe -- \
//!     --keyword ATRI --keyword 千恋万花 --all --out tmp/resource-search-report
//! ```

use gamelaucher_core::resource_search::context::SearchConfig;
use gamelaucher_core::resource_search::transport::UreqTransport;
use gamelaucher_core::resource_search::types::{SourceOutcome, SourceState};
use gamelaucher_core::resource_search::{catalogue, context::SearchContext};
use std::path::PathBuf;

struct Options {
    keywords: Vec<String>,
    out: PathBuf,
    parallel: usize,
    include_disabled: bool,
    only: Vec<String>,
    local_dirs: Vec<PathBuf>,
}

fn parse_options() -> Result<Options, String> {
    let mut options = Options {
        keywords: Vec::new(),
        out: PathBuf::from("tmp/resource-search-report"),
        parallel: 6,
        include_disabled: true,
        only: Vec::new(),
        local_dirs: Vec::new(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--keyword" => options
                .keywords
                .push(args.next().ok_or("--keyword needs a value")?),
            "--out" => options.out = PathBuf::from(args.next().ok_or("--out needs a value")?),
            "--parallel" => {
                options.parallel = args
                    .next()
                    .ok_or("--parallel needs a value")?
                    .parse()
                    .map_err(|error| format!("--parallel: {error}"))?
            }
            "--only" => options
                .only
                .push(args.next().ok_or("--only needs a value")?),
            "--local-index-dir" => options.local_dirs.push(PathBuf::from(
                args.next().ok_or("--local-index-dir needs a value")?,
            )),
            "--enabled-only" => options.include_disabled = false,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if options.keywords.is_empty() {
        options.keywords = vec![
            "ATRI".to_string(),
            "千恋万花".to_string(),
            "Summer Pockets".to_string(),
        ];
    }
    Ok(options)
}

struct SourceProbe {
    source_id: String,
    name: String,
    state: &'static str,
    upstream_id: String,
    error: Option<String>,
    observed: Vec<(String, String, usize, String)>,
    hit_keyword: Option<String>,
    first_link: Option<String>,
    first_title: Option<String>,
    elapsed_ms: u64,
}

fn state_label(state: SourceState) -> &'static str {
    match state {
        SourceState::Enabled => "enabled",
        SourceState::Disabled => "disabled",
    }
}

fn main() {
    let options = match parse_options() {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };

    let mut config = SearchConfig::default();
    for directory in &options.local_dirs {
        config.local_index_dirs.push(directory.clone());
    }
    let transport = UreqTransport::new();

    let sources: Vec<_> = catalogue(&config)
        .into_iter()
        .filter(|handle| options.include_disabled || handle.is_enabled())
        .filter(|handle| options.only.is_empty() || options.only.iter().any(|id| id == handle.id()))
        .collect();

    println!(
        "probing {} sources with {} keyword(s), {} workers",
        sources.len(),
        options.keywords.len(),
        options.parallel
    );

    let probes: Vec<SourceProbe> = {
        let keywords = &options.keywords;
        let context = SearchContext::new(&transport, &config);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let collected: std::sync::Mutex<Vec<(usize, SourceProbe)>> =
            std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..options.parallel.max(1) {
                scope.spawn(|| loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if index >= sources.len() {
                        break;
                    }
                    let handle = &sources[index];
                    let mut observed = Vec::new();
                    let mut hit_keyword = None;
                    let mut first_link = None;
                    let mut first_title = None;
                    let mut elapsed_ms = 0;
                    for keyword in keywords {
                        let result = handle.search(keyword, &context);
                        elapsed_ms += result.elapsed_ms;
                        observed.push((
                            keyword.clone(),
                            outcome_label(result.outcome).to_string(),
                            result.count,
                            result.error.clone().unwrap_or_default(),
                        ));
                        if let Some(item) = result.items.iter().find(|item| {
                            gamelaucher_core::resource_search::html::title_matches(
                                &item.name, keyword,
                            )
                        }) {
                            hit_keyword = Some(keyword.clone());
                            first_link = Some(item.url.clone());
                            first_title = Some(item.name.clone());
                            break;
                        }
                    }
                    let last_error = observed
                        .iter()
                        .find(|(_, outcome, _, _)| outcome == "error")
                        .map(|(_, _, _, error)| error.clone())
                        .filter(|error| !error.is_empty())
                        .or_else(|| {
                            if first_link.is_none()
                                && observed.iter().any(|(_, _, count, _)| *count > 0)
                            {
                                Some("搜索响应未包含匹配标题".to_string())
                            } else {
                                None
                            }
                        });

                    collected.lock().expect("probe collection").push((
                        index,
                        SourceProbe {
                            source_id: handle.id().to_string(),
                            name: handle.name().to_string(),
                            state: state_label(handle.state()),
                            upstream_id: handle.upstream_id().to_string(),
                            error: last_error,
                            observed,
                            hit_keyword,
                            first_link,
                            first_title,
                            elapsed_ms,
                        },
                    ));
                    println!("done: {}", handle.id());
                });
            }
        });
        let mut collected = collected.into_inner().expect("probe collection");
        collected.sort_by_key(|(index, _)| *index);
        collected.into_iter().map(|(_, probe)| probe).collect()
    };

    let mut markdown = String::from(
        "| source id | name | upstream state | upstream module | hit keyword | count | first hit title | first real link | state |\n\
         | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n",
    );
    for probe in &probes {
        markdown.push_str(&format!(
            "| `{}` | {} | {} | `{}` | {} | {} | {} | {} | {} |\n",
            probe.source_id,
            probe.name,
            probe.state,
            probe.upstream_id,
            probe.hit_keyword.as_deref().unwrap_or("-"),
            probe
                .observed
                .iter()
                .find(|(keyword, _, _, _)| Some(keyword) == probe.hit_keyword.as_ref())
                .map(|(_, _, count, _)| count.to_string())
                .unwrap_or_else(|| "0".to_string()),
            probe.first_title.as_deref().unwrap_or("-"),
            probe.first_link.as_deref().unwrap_or("-"),
            probe.error.as_deref().unwrap_or("alert-free"),
        ));
    }

    let json = serde_json::json!({
        "keywords": options.keywords,
        "source_count": sources.len(),
        "sources": probes.iter().map(|probe| serde_json::json!({
            "source_id": probe.source_id,
            "name": probe.name,
            "upstream_state": probe.state,
            "upstream_module": probe.upstream_id,
            "hit_keyword": probe.hit_keyword,
            "first_title": probe.first_title,
            "first_link": probe.first_link,
            "elapsed_ms": probe.elapsed_ms,
            "observed": probe.observed.iter().map(|(keyword, outcome, count, error)| serde_json::json!({
                "keyword": keyword,
                "outcome": outcome,
                "count": count,
                "error": error,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    });

    let markdown_path = options.out.with_extension("md");
    let json_path = options.out.with_extension("json");
    // The report is the deliverable of a probe run, so a run that cannot write it
    // has to fail instead of printing a success line for a missing file.
    if let Some(parent) = options.out.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                eprintln!("cannot create {}: {error}", parent.display());
                std::process::exit(1);
            }
        }
    }
    if let Err(error) = std::fs::write(&markdown_path, &markdown) {
        eprintln!("cannot write {}: {error}", markdown_path.display());
        std::process::exit(1);
    }
    let json_text = match serde_json::to_string_pretty(&json) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("cannot serialize the report: {error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = std::fs::write(&json_path, json_text) {
        eprintln!("cannot write {}: {error}", json_path.display());
        std::process::exit(1);
    }

    let ok = probes
        .iter()
        .filter(|probe| probe.first_link.is_some())
        .count();
    println!(
        "\n{ok}/{} sources returned a matching title and link\nreport: {}\njson: {}",
        probes.len(),
        markdown_path.display(),
        json_path.display()
    );
}

fn outcome_label(outcome: SourceOutcome) -> &'static str {
    match outcome {
        SourceOutcome::Ok => "ok",
        SourceOutcome::Empty => "empty",
        SourceOutcome::Error => "error",
        SourceOutcome::Skipped => "skipped",
    }
}
