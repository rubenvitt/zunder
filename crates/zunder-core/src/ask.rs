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
/// Attachments (screenshots, mockups) shown with one question.
pub const MAX_QUESTION_ATTACHMENTS: usize = 3;
/// Attachments of one `ask` in all (questions and options together).
pub const MAX_ASK_ATTACHMENTS: usize = 8;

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
    /// ID of an attachment (screenshot or mockup) that shows this option.
    #[serde(default)]
    pub attachment: Option<String>,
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
    /// IDs of attachments (screenshots or mockups) shown with the question.
    /// The server keeps their bytes only until the question is answered.
    #[serde(default)]
    pub attachments: Vec<String>,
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
    let attachments = attachment_ids(&ask);
    if attachments.len() > MAX_ASK_ATTACHMENTS {
        return Err(format!(
            "„ask“: höchstens {MAX_ASK_ATTACHMENTS} Anhänge je Rückfrage."
        ));
    }
    let mut seen = HashSet::new();
    for id in &attachments {
        if !seen.insert(*id) {
            return Err(format!("„ask“: der Anhang „{id}“ kommt doppelt vor."));
        }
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

/// The attachment IDs of an ask in order: per question its own, then those
/// of its options.
pub fn attachment_ids(ask: &Ask) -> Vec<&str> {
    ask.questions
        .iter()
        .flat_map(|q| {
            q.attachments
                .iter()
                .map(String::as_str)
                .chain(q.options.iter().filter_map(|o| o.attachment.as_deref()))
        })
        .collect()
}

fn attachment_id(id: &str) -> Result<(), String> {
    if Id::parse(id).is_none() {
        return Err("„ask“: ein Anhang muss eine Anhang-ID sein (aus upload_attachment).".into());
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
    if q.attachments.len() > MAX_QUESTION_ATTACHMENTS {
        return Err(format!(
            "„ask“: höchstens {MAX_QUESTION_ATTACHMENTS} Anhänge je Frage."
        ));
    }
    for id in &q.attachments {
        attachment_id(id)?;
    }
    for o in &q.options {
        if let Some(id) = &o.attachment {
            attachment_id(id)?;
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
    const FORM: &str = "ein Objekt";

    fn a(n: usize) -> String {
        "a".repeat(n)
    }

    fn opts(n: usize) -> Value {
        Value::Array(
            (0..n)
                .map(|i| json!({"label": format!("Option {i}")}))
                .collect(),
        )
    }

    fn q() -> Value {
        json!({"question": "Welches Backend?", "options": opts(2)})
    }

    /// A question with `key` set to `value`.
    fn qk(key: &str, value: Value) -> Value {
        let mut v = q();
        v[key] = value;
        v
    }

    fn asks(question: Value) -> Value {
        json!({ "questions": [question] })
    }

    /// A complete approval with `key` replaced by `value`.
    fn approval(key: &str, value: Value) -> Value {
        let mut v = json!({
            "kind": "approval",
            "document": {"title": "ADR-0129", "markdown": "# Entwurf"},
            "decisions": [{"text": "a"}, {"text": "b"}, {"text": "c"}, {"text": "d"}],
            "notes": ["HUEL-02 läuft unabhängig."],
        });
        v[key] = value;
        v
    }

    fn doc(key: &str, value: Value) -> Value {
        let mut d = json!({"title": "T", "markdown": "# M"});
        d[key] = value;
        approval("document", d)
    }

    fn ok(v: Value) {
        assert_eq!(validate_ask(&v), Ok(()), "{v}");
    }

    fn rej(v: Value, fragment: &str) {
        let e = validate_ask(&v).expect_err(&v.to_string());
        assert!(e.contains(fragment), "{fragment:?} not in {e:?} for {v}");
    }

    /// Accepted at `max`, rejected at `max + 1` with `fragment`.
    fn limit(max: usize, fragment: &str, make: impl Fn(String) -> Value) {
        ok(make(a(max)));
        rej(make(a(max + 1)), fragment);
    }

    #[test]
    fn valid_asks() {
        ok(json!({"questions": [{
            "header": "Backend", "question": "Welches Backend?", "multi": false,
            "options": [{"label": "SQLite", "description": "liegt schon im Projekt"}, {"label": "Postgres"}],
            "recommended": 0,
        }], "context": "Begründung"}));
        ok(asks(qk("multi", json!(true))));
        ok(approval("kind", json!("approval")));
        ok(json!({"questions": [q()], "document": {"title": "T", "url": "https://x.de/a"}}));
        ok(doc("url", json!("https://x.de/a")));
        let mut with_questions = approval("questions", json!([q()]));
        with_questions["notes"] = json!([]);
        ok(with_questions);
    }

    #[test]
    fn null_where_the_core_allows_it() {
        ok(asks(qk("header", json!(null))));
        ok(asks(qk("recommended", json!(null))));
        ok(json!({"questions": [q()], "context": null, "document": null}));
        ok(
            json!({"questions": [{"question": "F?", "options": [{"label": "A", "description": null}, {"label": "B"}]}]}),
        );
        ok(doc("url", json!(null)));
        ok(approval(
            "document",
            json!({"title": "T", "url": "https://x.de", "markdown": null}),
        ));
    }

    #[test]
    fn null_where_it_is_not_allowed() {
        rej(json!({"kind": null, "questions": [q()]}), FORM);
        rej(json!({"questions": null}), FORM);
        rej(asks(qk("multi", json!(null))), FORM);
        rej(approval("decisions", json!(null)), FORM);
        rej(approval("notes", json!(null)), FORM);
        rej(json!(null), FORM);
    }

    #[test]
    fn shape_errors() {
        rej(json!("text"), FORM);
        rej(json!({"kind": "x", "questions": [q()]}), FORM);
        rej(json!({"questions": [q()], "extra": 1}), FORM);
        rej(asks(qk("extra", json!(1))), FORM);
        rej(asks(qk("recommended", json!(-1))), FORM);
    }

    #[test]
    fn counts() {
        rej(json!({"questions": []}), "mindestens eine Frage");
        ok(json!({"questions": vec![q(); 4]}));
        rej(json!({"questions": vec![q(); 5]}), "höchstens 4 Fragen");
        ok(asks(json!({"question": "F?", "options": opts(2)})));
        rej(
            asks(json!({"question": "F?", "options": opts(1)})),
            "2 bis 6 Optionen",
        );
        ok(asks(json!({"question": "F?", "options": opts(6)})));
        rej(
            asks(json!({"question": "F?", "options": opts(7)})),
            "2 bis 6 Optionen",
        );
        let decisions = |n: usize| {
            json!((0..n)
                .map(|i| json!({"text": i.to_string()}))
                .collect::<Vec<_>>())
        };
        ok(approval("decisions", decisions(12)));
        rej(
            approval("decisions", decisions(13)),
            "höchstens 12 Entscheidungen",
        );
        ok(approval("notes", json!(vec!["a"; 6])));
        rej(
            approval("notes", json!(vec!["a"; 7])),
            "höchstens 6 Hinweise",
        );
    }

    #[test]
    fn character_limits() {
        limit(300, "eine Frage darf höchstens 300", |s| {
            asks(qk("question", json!(s)))
        });
        limit(24, "„header“ darf höchstens 24", |s| {
            asks(qk("header", json!(s)))
        });
        limit(60, "eine Option darf höchstens 60", |s| {
            asks(json!({"question": "F?", "options": [{"label": s}, {"label": "B"}]}))
        });
        limit(200, "eine Beschreibung darf höchstens 200", |s| {
            asks(
                json!({"question": "F?", "options": [{"label": "A", "description": s}, {"label": "B"}]}),
            )
        });
        limit(
            20_000,
            "„context“ darf höchstens 20000",
            |s| json!({"questions": [q()], "context": s}),
        );
        limit(120, "Titel des Dokuments darf höchstens 120", |s| {
            doc("title", json!(s))
        });
        limit(200_000, "„markdown“ darf höchstens 200000", |s| {
            doc("markdown", json!(s))
        });
        limit(300, "eine Entscheidung darf höchstens 300", |s| {
            approval("decisions", json!([{"text": s}]))
        });
        limit(300, "ein Hinweis darf höchstens 300", |s| {
            approval("notes", json!([s]))
        });
        // Characters, not bytes.
        ok(asks(
            json!({"question": "F?", "options": [{"label": "ä".repeat(60)}, {"label": "B"}]}),
        ));
        ok(asks(qk("question", json!("😀".repeat(300)))));
        rej(
            asks(qk("question", json!("😀".repeat(301)))),
            "höchstens 300",
        );
    }

    #[test]
    fn question_rules() {
        rej(
            asks(json!({"question": "F?", "options": [{"label": "A"}, {"label": "A"}]})),
            "doppelt",
        );
        rej(
            asks(qk("question", json!("  "))),
            "eine Frage darf nicht leer",
        );
        ok(asks(qk("recommended", json!(1))));
        rej(asks(qk("recommended", json!(2))), "„recommended“");
    }

    const A1: &str = "a77ach00000000000000000a";
    const A2: &str = "a77ach00000000000000000b";

    #[test]
    fn attachments() {
        ok(asks(qk("attachments", json!([A1]))));
        ok(asks(qk("attachments", json!([]))));
        ok(asks(
            json!({"question": "F?", "options": [{"label": "A", "attachment": A1}, {"label": "B", "attachment": null}]}),
        ));
        ok(asks(
            json!({"question": "F?", "attachments": [A1], "options": [{"label": "A", "attachment": A2}, {"label": "B"}]}),
        ));
        rej(asks(qk("attachments", json!(null))), FORM);
        rej(asks(qk("attachments", json!("x"))), FORM);
        rej(asks(qk("attachments", json!(["nope"]))), "Anhang-ID");
        rej(
            asks(
                json!({"question": "F?", "options": [{"label": "A", "attachment": "../x"}, {"label": "B"}]}),
            ),
            "Anhang-ID",
        );
        rej(
            asks(qk("attachments", json!([A1, A2, A1, A2]))),
            "höchstens 3 Anhänge je Frage",
        );
        rej(asks(qk("attachments", json!([A1, A1]))), "doppelt");
        rej(
            json!({"questions": [qk("attachments", json!([A1])), qk("attachments", json!([A1]))]}),
            "doppelt",
        );
        let ids: Vec<String> = (0..9)
            .map(|i| format!("a77ach0000000000000000{i:02}"))
            .collect();
        let q3 = |n: usize| qk("attachments", json!(ids[n * 3..(n * 3 + 3).min(9)]));
        ok(json!({"questions": [q3(0), q3(1), qk("attachments", json!(ids[6..8]))]}));
        rej(
            json!({"questions": [q3(0), q3(1), q3(2)]}),
            "höchstens 8 Anhänge je Rückfrage",
        );
        let ask: Ask = serde_json::from_value(json!({"questions": [
            {"question": "F?", "attachments": [A1], "options": [{"label": "A", "attachment": A2}, {"label": "B"}]}
        ]}))
        .unwrap();
        assert_eq!(attachment_ids(&ask), vec![A1, A2]);
    }

    #[test]
    fn approval_rules() {
        rej(
            json!({"kind": "approval", "decisions": []}),
            "braucht ein „document“",
        );
        rej(
            approval("document", json!({"title": "T"})),
            "„markdown“ oder „url“",
        );
        rej(
            approval("document", json!({"title": "T", "markdown": "  "})),
            "„markdown“ oder „url“",
        );
        rej(doc("url", json!("ftp://x.de/a")), "http(s)-URL");
        rej(doc("url", json!("/relativ")), "http(s)-URL");
    }

    fn good(v: Value) {
        assert_eq!(validate_answers(&v), Ok(()), "{v}");
    }

    fn rej_a(v: Value, fragment: &str) {
        let e = validate_answers(&v).expect_err(&v.to_string());
        assert!(e.contains(fragment), "{fragment:?} not in {e:?} for {v}");
    }

    fn ans(answers: Value) -> Value {
        json!({"ask_comment_id": CID, "answers": answers})
    }

    fn decisions(d: Value) -> Value {
        json!({"ask_comment_id": CID, "decisions": d})
    }

    fn limit_a(max: usize, fragment: &str, make: impl Fn(String) -> Value) {
        good(make(a(max)));
        rej_a(make(a(max + 1)), fragment);
    }

    #[test]
    fn valid_answers() {
        good(ans(json!([{"selected": ["SQLite"]}])));
        good(ans(json!([{"selected": [], "other": "Etwas anderes"}])));
        good(ans(json!([{"selected": ["A", "B"], "other": "und mehr"}])));
        good(
            json!({"ask_comment_id": CID, "verdict": "approved", "decisions": [{"ok": true}, {"ok": true}], "note": "Danke"}),
        );
        good(
            json!({"ask_comment_id": CID, "verdict": "changes", "decisions": [{"ok": true}, {"ok": false, "note": "so nicht"}]}),
        );
        good(json!({"ask_comment_id": CID}));
    }

    #[test]
    fn null_in_answers() {
        good(ans(json!([{"selected": ["A"], "other": null}])));
        good(json!({"ask_comment_id": CID, "verdict": null, "note": null}));
        good(decisions(json!([{"ok": true, "note": null}])));
        rej_a(ans(json!([{"selected": null, "other": "x"}])), FORM);
        rej_a(json!({"ask_comment_id": CID, "decisions": null}), FORM);
        rej_a(json!({"ask_comment_id": CID, "answers": null}), FORM);
        rej_a(json!({"ask_comment_id": null}), FORM);
        rej_a(json!(null), FORM);
    }

    #[test]
    fn invalid_answers() {
        rej_a(json!({"ask_comment_id": "x"}), "Kommentar-ID");
        rej_a(ans(json!([{"selected": []}])), "„selected“ oder „other“");
        rej_a(
            ans(json!([{"selected": [], "other": " "}])),
            "„selected“ oder „other“",
        );
        rej_a(ans(json!([{"selected": ["A"], "extra": 1}])), FORM);
        rej_a(json!({"ask_comment_id": CID, "verdict": "x"}), FORM);
        rej_a(json!({"ask_comment_id": CID, "extra": 1}), FORM);
        rej_a(json!("text"), FORM);
        rej_a(ans(json!([{"selected": ["A", "A"]}])), "doppelt gewählt");
        rej_a(
            json!({"ask_comment_id": CID, "verdict": "approved", "decisions": [{"ok": true}, {"ok": false, "note": "nein"}]}),
            "„approved“ verlangt",
        );
        rej_a(
            json!({"ask_comment_id": CID, "verdict": "changes", "decisions": [{"ok": false}]}),
            "braucht eine „note“",
        );
        rej_a(
            decisions(json!([{"ok": false, "note": "  "}])),
            "braucht eine „note“",
        );
    }

    #[test]
    fn answer_limits() {
        limit_a(2000, "„other“ darf höchstens 2000", |s| {
            ans(json!([{"other": s}]))
        });
        limit_a(60, "eine gewählte Option darf höchstens 60", |s| {
            ans(json!([{"selected": [s]}]))
        });
        limit_a(2000, "eine „note“ darf höchstens 2000", |s| {
            decisions(json!([{"ok": false, "note": s}]))
        });
        limit_a(
            2000,
            "„note“ darf höchstens 2000",
            |s| json!({"ask_comment_id": CID, "note": s}),
        );
        good(ans(json!(vec![json!({"selected": ["A"]}); 4])));
        rej_a(
            ans(json!(vec![json!({"selected": ["A"]}); 5])),
            "höchstens 4 Antworten",
        );
        let labels = |n: usize| json!((0..n).map(|i| format!("L{i}")).collect::<Vec<_>>());
        good(ans(json!([{"selected": labels(6)}])));
        rej_a(
            ans(json!([{"selected": labels(7)}])),
            "höchstens 6 gewählte",
        );
        let ds = |n: usize| json!(vec![json!({"ok": true}); n]);
        good(decisions(ds(12)));
        rej_a(decisions(ds(13)), "höchstens 12 Entscheidungen");
    }
}
