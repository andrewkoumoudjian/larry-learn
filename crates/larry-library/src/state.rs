//! The Socratic save-state block (`LARRY-STATE v1`) a learner can carry between chats.
//!
//! `learn_state_export` prints the block; `learn_state_import` reads one back. It holds what the
//! doctrine says matters when a sitting resumes: the topic and goal, the map with its levels and
//! review dates, the misconceptions, the ground already covered and the next focus. Levels come
//! back as the **starting point** (like placement), and the evidence behind them is imported as
//! `imported`, which never counts toward a raise.
//!
//! The format is one field per line, `key: value`, with ` | ` between the parts of a value, so a
//! model can read it and a human can edit it.

use crate::date;
use crate::error::{Error, Result};
use crate::evidence::{self, Evidence};
use crate::objective::{Objective, ObjectiveMeta};
use crate::phase::Phase;
use crate::skillmap::{Misconception, SkillMap, Subskill};

/// The first line of every save-state block.
pub const STATE_HEADER: &str = "LARRY-STATE v1";

/// The save-state block for an objective.
pub fn export_state(objective: &Objective) -> Result<String> {
    Ok(render_state(objective.meta(), &objective.skill_map()?))
}

/// The block for a meta and a map already in hand.
pub fn render_state(meta: &ObjectiveMeta, map: &SkillMap) -> String {
    let mut out = String::from(STATE_HEADER);
    out.push('\n');
    field(&mut out, "topic", &map.topic);
    field(&mut out, "target", &map.target_level.to_string());
    field(&mut out, "phase", resolve_phase(meta, map).as_str());
    field(&mut out, "goal", &clean(&meta.goal));
    for subskill in &map.subskills {
        let review = subskill.next_review.as_deref().unwrap_or("-");
        out.push_str(&format!(
            "subskill: {} | {} | level {} | next review {review}\n",
            clean(&subskill.id),
            clean(&subskill.name),
            subskill.level.min(5)
        ));
    }
    for subskill in &map.subskills {
        let graded = subskill
            .evidence
            .iter()
            .filter(|entry| entry.result.is_some())
            .count();
        if graded == 0 {
            continue;
        }
        let passes = subskill
            .evidence
            .iter()
            .filter(|entry| entry.is_countable_pass())
            .count();
        let latest = subskill
            .evidence
            .iter()
            .rev()
            .find_map(|entry| entry.note.as_deref())
            .unwrap_or("-");
        out.push_str(&format!(
            "covered: {} | {graded} graded, {passes} passes | {}\n",
            clean(&subskill.id),
            clean(latest)
        ));
    }
    for subskill in &map.subskills {
        for misconception in &subskill.misconceptions {
            out.push_str(&format!(
                "misconception: {} | {} | exposed_by {} | at {} | resolved {}\n",
                clean(&subskill.id),
                clean(&misconception.text),
                misconception.exposed_by.as_deref().unwrap_or("-"),
                misconception.at,
                misconception.resolved_at.as_deref().unwrap_or("-")
            ));
        }
    }
    for (subskill, focus) in next_focus(map) {
        out.push_str(&format!(
            "next: {} | level {}/{} | {focus}\n",
            clean(&subskill.id),
            subskill.level.min(5),
            map.target_level
        ));
    }
    out
}

/// A save-state block read back into a skill map.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedState {
    /// Format version, 1.
    pub version: u32,
    /// The topic.
    pub topic: String,
    /// The level every subskill has to reach.
    pub target_level: u8,
    /// The goal, as the block carried it.
    pub goal: String,
    /// The phase to resume in, when the block named a resumable one.
    pub phase: Option<Phase>,
    /// The rebuilt map: levels as the starting point, one `imported` entry each.
    pub map: SkillMap,
    /// How many misconceptions came across.
    pub misconceptions: usize,
}

impl ImportedState {
    /// The rebuilt skill map, ready to save.
    pub fn into_map(self) -> SkillMap {
        self.map
    }
}

/// Read a `LARRY-STATE v1` block back into a skill map.
///
/// Unknown lines are ignored, so a block written by a later Larry still imports. A block without
/// the header is refused rather than guessed at.
pub fn import_state(text: &str) -> Result<ImportedState> {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let header = lines.next().unwrap_or_default().trim();
    if header != STATE_HEADER {
        return Err(Error::Invalid(format!(
            "not a save-state block: expected a first line of '{STATE_HEADER}', found '{header}'"
        )));
    }
    let today = date::today();
    let mut topic = String::new();
    let mut target_level = 4u8;
    let mut goal = String::new();
    let mut phase = None;
    let mut rows: Vec<(String, String, u8, Option<String>)> = Vec::new();
    let mut notes: Vec<(String, String)> = Vec::new();
    let mut misconceptions: Vec<MisconceptionRow> = Vec::new();
    for line in lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let parts: Vec<&str> = value.split('|').map(str::trim).collect();
        match key.trim() {
            "topic" => topic = value.trim().to_owned(),
            "goal" => goal = value.trim().to_owned(),
            "target" => target_level = parse_u8(value).unwrap_or(4).min(5),
            "phase" => phase = Phase::from_token(value),
            "subskill" if parts.len() >= 3 => rows.push((
                parts[0].to_owned(),
                parts[1].to_owned(),
                parts[2]
                    .strip_prefix("level ")
                    .and_then(parse_u8)
                    .unwrap_or(0),
                parts
                    .get(3)
                    .and_then(|part| part.strip_prefix("next review "))
                    .filter(|date| *date != "-")
                    .map(str::to_owned),
            )),
            "covered" if parts.len() >= 3 => notes.push((parts[0].to_owned(), parts[2].to_owned())),
            "misconception" if parts.len() >= 5 => misconceptions.push(MisconceptionRow {
                subskill: parts[0].to_owned(),
                text: parts[1].to_owned(),
                exposed_by: stripped(parts[2], "exposed_by ").filter(|id| id != "-"),
                at: parts[3].trim_start_matches("at ").to_owned(),
                resolved_at: stripped(parts[4], "resolved ").filter(|when| *when != "-"),
            }),
            _ => {}
        }
    }
    if rows.is_empty() {
        return Err(Error::Invalid(
            "the save-state block has no subskill lines".to_owned(),
        ));
    }
    let mut map = SkillMap::new(topic.clone(), target_level);
    for (id, name, level, next_review) in rows {
        let mut subskill = Subskill::new(id.clone(), name);
        subskill.level = level.min(5);
        subskill.next_review =
            next_review.or_else(|| evidence::next_review_date(subskill.level, &today));
        let note = notes
            .iter()
            .find(|(row, _)| *row == id)
            .map(|(_, note)| note.clone())
            .unwrap_or_else(|| format!("imported at level {level}"));
        subskill.evidence.push(Evidence::imported(note));
        map.subskills.push(subskill);
    }
    let mut logged = 0;
    for row in misconceptions {
        if let Some(subskill) = map.subskill_mut(&row.subskill) {
            subskill.misconceptions.push(Misconception {
                text: row.text,
                exposed_by: row.exposed_by,
                at: row.at,
                resolved_at: row.resolved_at,
                // The block carries the day a misconception was dissolved, not the question that
                // dissolved it; the map learns that when the work happens in this app.
                resolved_by: None,
            });
            logged += 1;
        }
    }
    Ok(ImportedState {
        version: 1,
        topic,
        target_level,
        goal,
        phase,
        map,
        misconceptions: logged,
    })
}

/// One `misconception:` line, before it is attached to its subskill.
struct MisconceptionRow {
    subskill: String,
    text: String,
    exposed_by: Option<String>,
    at: String,
    resolved_at: Option<String>,
}

/// The phase an objective is in, filling in the default for a file written before phases existed.
fn resolve_phase(meta: &ObjectiveMeta, map: &SkillMap) -> Phase {
    meta.phase.clone().unwrap_or_else(|| {
        if map.has_graded_evidence() {
            Phase::Learning
        } else {
            Phase::Diagnosing
        }
    })
}

/// The subskills below target, weakest first, with what to do about each one.
fn next_focus(map: &SkillMap) -> Vec<(&Subskill, String)> {
    let today = date::today();
    let mut rows: Vec<(&Subskill, String)> = map
        .subskills
        .iter()
        .filter(|subskill| subskill.level < map.target_level)
        .map(|subskill| {
            let due = subskill
                .next_review
                .as_deref()
                .is_some_and(|next| next <= today.as_str());
            let focus = if due {
                format!(
                    "review, due {}",
                    subskill.next_review.as_deref().unwrap_or("-")
                )
            } else if subskill.level == 0 {
                "diagnose".to_owned()
            } else {
                format!("raise to {}", subskill.level.saturating_add(1))
            };
            (subskill, focus)
        })
        .collect();
    rows.sort_by(|(a, _), (b, _)| a.level.cmp(&b.level).then_with(|| a.id.cmp(&b.id)));
    rows
}

fn field(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(": ");
    out.push_str(value);
    out.push('\n');
}

/// Keep one value on one line and out of the `|` separator.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\n' | '\r' => out.push(' '),
            '|' => out.push('/'),
            other => out.push(other),
        }
    }
    out.trim().to_owned()
}

/// The tail of `text` after `prefix`, or `None` when it does not start with it.
fn stripped(text: &str, prefix: &str) -> Option<String> {
    text.strip_prefix(prefix).map(|rest| rest.trim().to_owned())
}

/// A small number, or `None` when the text is not one.
fn parse_u8(text: &str) -> Option<u8> {
    text.trim().parse().ok()
}
