//! `larry.kb.search()` and `larry.kb.anchors()`: the two reads over the subject's sources.
//!
//! Both delegate to the injected [`crate::kb::KbProvider`], which is `NoKb` until `crates/larry-kb`
//! implements it. With no corpus they return empty lists — and `larry.context().kb.note` says why, so
//! an empty list is never read as "no match".

use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::api::known_subskill;
use crate::host::LarryHost;
use crate::refusal::{Args, Refused};

/// Up to `k` passages matching a query, best first.
pub fn search(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let query = Args::arg_str("kb.search", args, 0, "query")?;
    let options = Args::optional_object("kb.search", args, 1)?;
    let k = options.get_uint("k", 5, (1, 50));
    let subskill = options.get_str("subskill");
    if let Some(subskill) = subskill.as_deref() {
        known_subskill(&host.objective(None)?.skill_map()?, subskill, "kb.search")?;
    }
    let hits: Vec<Value> = host
        .kb()
        .search(host.dir(), &query, k, subskill.as_deref())
        .into_iter()
        .map(|hit| {
            json!({
                "id": hit.id,
                "title": hit.title,
                "snippet": hit.snippet,
                "score": hit.score,
                "source": hit.source,
                "locator": hit.locator,
                "link": hit.link,
                "subskill": hit.subskill,
            })
        })
        .collect();
    Ok(Value::Array(hits))
}

/// Up to `k` passages that ground one subskill.
pub fn anchors(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let subskill = Args::arg_str("kb.anchors", args, 0, "subskill")?;
    known_subskill(&host.objective(None)?.skill_map()?, &subskill, "kb.anchors")?;
    let options = Args::optional_object("kb.anchors", args, 1)?;
    let k = options.get_uint("k", 3, (1, 20));
    let anchors: Vec<Value> = host
        .kb()
        .anchors(host.dir(), &subskill, k)
        .into_iter()
        .map(|anchor| {
            json!({
                "subskill": anchor.subskill,
                "locator": anchor.locator,
                "title": anchor.title,
                "snippet": anchor.snippet,
                "source": anchor.source,
                "link": anchor.link,
            })
        })
        .collect();
    Ok(Value::Array(anchors))
}
