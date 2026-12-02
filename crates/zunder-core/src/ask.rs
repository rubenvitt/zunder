//! Structured questions of an agent ("Rückfrage") and the human's answers.
//!
//! The question comment carries an optional JSON field `ask`, the answer
//! comment `answers`. Both are stored as raw JSON on [`crate::Comment`]; the
//! typed shapes and the validation of the sync contract live here.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::Id;
use crate::model::is_http_url;

/// Questions per `ask` (at least one for [`AskKind::Questions`]).
pub const MAX_ASK_QUESTIONS: usize = 4;
/// Options per question.
pub const MIN_ASK_OPTIONS: usize = 2;
pub const MAX_ASK_OPTIONS: usize = 6;
pub const MAX_ASK_QUESTION_CHARS: usize = 300;
pub const MAX_ASK_HEADER_CHARS: usize = 24;
pub const MAX_ASK_LABEL_CHARS: usize = 60;
pub const MAX_ASK_DESCRIPTION_CHARS: usize = 200;
/// Markdown background of the agent (`ask.context`).
pub const MAX_ASK_CONTEXT_CHARS: usize = 20_000;
pub const MAX_ASK_DOCUMENT_TITLE_CHARS: usize = 120;
pub const MAX_ASK_DOCUMENT_CHARS: usize = 200_000;
/// Decisions of an approval.
pub const MAX_ASK_DECISIONS: usize = 12;
pub const MAX_ASK_DECISION_CHARS: usize = 300;
pub const MAX_ASK_NOTES: usize = 6;
pub const MAX_ASK_NOTE_CHARS: usize = 300;
/// Free text of an answer (`other`, notes).
pub const MAX_ANSWER_CHARS: usize = 2000;

/// Kind of a structured question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskKind {
    /// Questions with options (default).
    #[default]
    Questions,
    /// Approval of a draft with decisions.
    Approval,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskOption {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskQuestion {
    #[serde(default)]
    pub header: Option<String>,
    pub question: String,
    pub options: Vec<AskOption>,
    /// Index into `options`.
    #[serde(default)]
    pub recommended: Option<usize>,
    #[serde(default)]
    pub multi: bool,
}

/// The draft of an approval: `markdown` and/or an http(s) `url`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskDocument {
    pub title: String,
    #[serde(default)]
    pub markdown: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskDecision {
    pub text: String,
}

/// Value of the comment field `ask`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    #[serde(default)]
    pub kind: AskKind,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub questions: Vec<AskQuestion>,
    #[serde(default)]
    pub document: Option<AskDocument>,
    #[serde(default)]
    pub decisions: Vec<AskDecision>,
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Verdict of an approval answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approved,
    Changes,
}

/// Answer to one question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionAnswer {
    #[serde(default)]
    pub selected: Vec<String>,
    #[serde(default)]
    pub other: Option<String>,
}

/// Answer to one decision of an approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionAnswer {
    pub ok: bool,
    #[serde(default)]
    pub note: Option<String>,
}

/// Value of the comment field `answers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    pub ask_comment_id: String,
    #[serde(default)]
    pub answers: Vec<QuestionAnswer>,
    #[serde(default)]
    pub verdict: Option<Verdict>,
    #[serde(default)]
    pub decisions: Vec<DecisionAnswer>,
    #[serde(default)]
    pub note: Option<String>,
}

fn too_long(what: &str, max: usize, s: &str) -> Result<(), String> {
    if s.chars().count() > max {
        return Err(format!("{what} darf höchstens {max} Zeichen lang sein."));
    }
    Ok(())
}

fn non_blank(what: &str, s: &str) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err(format!("{what} darf nicht leer sein."));
    }
    Ok(())
}

/// Validates the value of the comment field `ask`.
pub fn validate_ask(v: &Value) -> Result<(), String> {
    let ask: Ask = serde_json::from_value(v.clone()).map_err(|_| {
        "„ask“ muss null oder ein Objekt {\"kind\"?: \"questions\"|\"approval\", \"context\"?, \
         \"questions\"?: […], \"document\"?, \"decisions\"?, \"notes\"?} sein (unbekannte \
         Schlüssel sind nicht erlaubt)."
            .to_string()
    })?;
    if let Some(c) = &ask.context {
        too_long("„ask“: „context“", MAX_ASK_CONTEXT_CHARS, c)?;
    }
    if ask.questions.len() > MAX_ASK_QUESTIONS {
        return Err(format!("„ask“: höchstens {MAX_ASK_QUESTIONS} Fragen."));
    }
    if ask.kind == AskKind::Questions && ask.questions.is_empty() {
        return Err("„ask“: mindestens eine Frage nötig.".into());
    }
    for q in &ask.questions {
        validate_question(q)?;
    }
    match (&ask.document, ask.kind) {
        (None, AskKind::Approval) => {
            return Err("„ask“: eine Freigabe braucht ein „document“.".into())
        }
        (Some(d), _) => validate_document(d)?,
        _ => {}
    }
    if ask.decisions.len() > MAX_ASK_DECISIONS {
        return Err(format!(
            "„ask“: höchstens {MAX_ASK_DECISIONS} Entscheidungen."
        ));
    }
    for d in &ask.decisions {
        non_blank("„ask“: eine Entscheidung", &d.text)?;
        too_long("„ask“: eine Entscheidung", MAX_ASK_DECISION_CHARS, &d.text)?;
    }
    if ask.notes.len() > MAX_ASK_NOTES {
        return Err(format!("„ask“: höchstens {MAX_ASK_NOTES} Hinweise."));
    }
    for n in &ask.notes {
        non_blank("„ask“: ein Hinweis", n)?;
        too_long("„ask“: ein Hinweis", MAX_ASK_NOTE_CHARS, n)?;
    }
    Ok(())
}

fn validate_question(q: &AskQuestion) -> Result<(), String> {
    non_blank("„ask“: eine Frage", &q.question)?;
    too_long("„ask“: eine Frage", MAX_ASK_QUESTION_CHARS, &q.question)?;
    if let Some(h) = &q.header {
        too_long("„ask“: „header“", MAX_ASK_HEADER_CHARS, h)?;
    }
    if !(MIN_ASK_OPTIONS..=MAX_ASK_OPTIONS).contains(&q.options.len()) {
        return Err(format!(
            "„ask“: jede Frage braucht {MIN_ASK_OPTIONS} bis {MAX_ASK_OPTIONS} Optionen."
        ));
    }
    let mut seen = HashSet::new();
    for o in &q.options {
        non_blank("„ask“: eine Option", &o.label)?;
        too_long("„ask“: eine Option", MAX_ASK_LABEL_CHARS, &o.label)?;
        if !seen.insert(o.label.as_str()) {
            return Err(format!(
                "„ask“: die Option „{}“ kommt in einer Frage doppelt vor.",
                o.label
            ));
        }
        if let Some(d) = &o.description {
            too_long("„ask“: eine Beschreibung", MAX_ASK_DESCRIPTION_CHARS, d)?;
        }
    }
    if q.recommended.is_some_and(|i| i >= q.options.len()) {
        return Err("„ask“: „recommended“ muss ein Index einer Option sein.".into());
    }
    Ok(())
}

fn validate_document(d: &AskDocument) -> Result<(), String> {
    non_blank("„ask“: der Titel des Dokuments", &d.title)?;
    too_long(
        "„ask“: der Titel des Dokuments",
        MAX_ASK_DOCUMENT_TITLE_CHARS,
        &d.title,
    )?;
    if d.markdown.as_deref().is_none_or(|m| m.trim().is_empty()) && d.url.is_none() {
        return Err("„ask“: ein „document“ braucht „markdown“ oder „url“.".into());
    }
    if let Some(m) = &d.markdown {
        too_long("„ask“: „markdown“", MAX_ASK_DOCUMENT_CHARS, m)?;
    }
    if let Some(u) = &d.url {
        if !is_http_url(u) {
            return Err("„ask“: die „url“ des Dokuments muss eine http(s)-URL sein.".into());
        }
    }
    Ok(())
}

/// Validates the value of the comment field `answers`. Whether the labels
/// and the count match the question needs the question comment and is not
/// checked here.
pub fn validate_answers(v: &Value) -> Result<(), String> {
    let a: Answers = serde_json::from_value(v.clone()).map_err(|_| {
        "„answers“ muss null oder ein Objekt {\"ask_comment_id\", \"answers\"?: […], \
         \"verdict\"?: \"approved\"|\"changes\", \"decisions\"?: […], \"note\"?} sein \
         (unbekannte Schlüssel sind nicht erlaubt)."
            .to_string()
    })?;
    if Id::parse(&a.ask_comment_id).is_none() {
        return Err("„answers“: „ask_comment_id“ muss eine Kommentar-ID sein.".into());
    }
    if a.answers.len() > MAX_ASK_QUESTIONS {
        return Err(format!(
            "„answers“: höchstens {MAX_ASK_QUESTIONS} Antworten."
        ));
    }
    for r in &a.answers {
        let other = r.other.as_deref().filter(|o| !o.trim().is_empty());
        if r.selected.is_empty() && other.is_none() {
            return Err("„answers“: jede Antwort braucht „selected“ oder „other“.".into());
        }
        if r.selected.len() > MAX_ASK_OPTIONS {
            return Err(format!(
                "„answers“: höchstens {MAX_ASK_OPTIONS} gewählte Optionen."
            ));
        }
        let mut seen = HashSet::new();
        for s in &r.selected {
            too_long("„answers“: eine gewählte Option", MAX_ASK_LABEL_CHARS, s)?;
            if !seen.insert(s.as_str()) {
                return Err(format!("„answers“: „{s}“ ist doppelt gewählt."));
            }
        }
        if let Some(o) = &r.other {
            too_long("„answers“: „other“", MAX_ANSWER_CHARS, o)?;
        }
    }
    if a.decisions.len() > MAX_ASK_DECISIONS {
        return Err(format!(
            "„answers“: höchstens {MAX_ASK_DECISIONS} Entscheidungen."
        ));
    }
    for d in &a.decisions {
        let note = d.note.as_deref().filter(|n| !n.trim().is_empty());
        if !d.ok && note.is_none() {
            return Err("„answers“: eine abgelehnte Entscheidung braucht eine „note“.".into());
        }
        if let Some(n) = &d.note {
            too_long("„answers“: eine „note“", MAX_ANSWER_CHARS, n)?;
        }
    }
    if a.verdict == Some(Verdict::Approved) && a.decisions.iter().any(|d| !d.ok) {
        return Err("„answers“: „approved“ verlangt, dass alle Entscheidungen passen.".into());
    }
    if let Some(n) = &a.note {
        too_long("„answers“: „note“", MAX_ANSWER_CHARS, n)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CID: &str = "c0mment00000000000000001";

    fn opts(n: usize) -> Value {
        Value::Array(
            (0..n)
                .map(|i| json!({"label": format!("Option {i}")}))
                .collect(),
        )
    }

    fn q(options: Value) -> Value {
        json!({"question": "Welches Backend?", "options": options})
    }

    fn ok(v: Value) {
        assert_eq!(validate_ask(&v), Ok(()), "{v}");
    }

    fn bad(v: Value) -> String {
        validate_ask(&v).expect_err(&v.to_string())
    }

    fn approval(extra: Value) -> Value {
        let mut v = json!({
            "kind": "approval",
            "document": {"title": "ADR-0129", "markdown": "# Entwurf"},
            "decisions": [{"text": "a"}, {"text": "b"}, {"text": "c"}, {"text": "d"}],
            "notes": ["HUEL-02 läuft unabhängig."],
        });
        for (k, val) in extra.as_object().unwrap() {
            v[k] = val.clone();
        }
        v
    }

    #[test]
    fn valid_asks() {
        ok(json!({"questions": [{
            "header": "Backend", "question": "Welches Backend?", "multi": false,
            "options": [{"label": "SQLite", "description": "liegt schon im Projekt"}, {"label": "Postgres"}],
            "recommended": 0,
        }], "context": "Begründung"}));
        ok(approval(json!({})));
        ok(approval(json!({"questions": [q(opts(2))]})));
        ok(json!({"questions": vec![q(opts(2)); 4]}));
        ok(json!({"questions": [q(opts(6))]}));
    }

    #[test]
    fn invalid_asks() {
        assert!(bad(json!({"questions": []})).contains("mindestens eine Frage"));
        assert!(bad(json!({"questions": vec![q(opts(2)); 5]})).contains("höchstens 4 Fragen"));
        bad(json!({"questions": [q(opts(1))]}));
        bad(json!({"questions": [q(opts(7))]}));
        assert!(
            bad(json!({"questions": [q(json!([{"label": "A"}, {"label": "A"}]))]}))
                .contains("doppelt")
        );
        let mut r = q(opts(2));
        r["recommended"] = json!(2);
        bad(json!({"questions": [r]}));
        bad(json!({"questions": [q(json!([{"label": "a".repeat(61)}, {"label": "B"}]))]}));
        ok(json!({"questions": [q(json!([{"label": "ä".repeat(60)}, {"label": "B"}]))]}));
        bad(json!({"kind": "approval", "decisions": []}));
        bad(approval(json!({"document": {"title": "T"}})));
        bad(approval(
            json!({"document": {"title": "T", "url": "ftp://x.de/a"}}),
        ));
        ok(approval(
            json!({"document": {"title": "T", "url": "https://x.de/a"}}),
        ));
        bad(approval(
            json!({"decisions": (0..13).map(|i| json!({"text": format!("{i}")})).collect::<Vec<_>>()}),
        ));
        bad(approval(json!({"notes": vec!["a"; 7]})));
        bad(json!({"kind": "x", "questions": [q(opts(2))]}));
        bad(json!({"questions": [q(opts(2))], "extra": 1}));
        bad(json!("text"));
    }

    fn good_answers(v: Value) {
        assert_eq!(validate_answers(&v), Ok(()), "{v}");
    }

    fn bad_answers(v: Value) -> String {
        validate_answers(&v).expect_err(&v.to_string())
    }

    #[test]
    fn valid_answers() {
        good_answers(json!({"ask_comment_id": CID, "answers": [{"selected": ["SQLite"]}]}));
        good_answers(
            json!({"ask_comment_id": CID, "answers": [{"selected": [], "other": "Etwas anderes"}]}),
        );
        good_answers(json!({
            "ask_comment_id": CID, "verdict": "approved",
            "decisions": [{"ok": true}, {"ok": true}], "note": "Danke",
        }));
        good_answers(json!({
            "ask_comment_id": CID, "verdict": "changes",
            "decisions": [{"ok": true}, {"ok": false, "note": "so nicht"}],
        }));
    }

    #[test]
    fn invalid_answers() {
        bad_answers(json!({"ask_comment_id": "x"}));
        bad_answers(json!({"ask_comment_id": CID, "answers": [{"selected": []}]}));
        bad_answers(json!({"ask_comment_id": CID, "answers": [{"selected": [], "other": " "}]}));
        bad_answers(json!({
            "ask_comment_id": CID, "verdict": "approved",
            "decisions": [{"ok": true}, {"ok": false, "note": "nein"}],
        }));
        assert!(bad_answers(json!({
            "ask_comment_id": CID, "verdict": "changes", "decisions": [{"ok": false}],
        }))
        .contains("note"));
        bad_answers(json!({"ask_comment_id": CID, "verdict": "x"}));
        bad_answers(json!({"ask_comment_id": CID, "answers": [{"other": "a".repeat(2001)}]}));
    }
}
