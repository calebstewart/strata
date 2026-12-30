//! An `ExitPlanMode` plan shown as a design (#378).
//!
//! When a hosted agent in plan mode asks to leave it, its permission
//! request carries the plan as markdown. strata-core writes that plan as a
//! page, [`PLAN_PATH`] in the agent's worktree, and shows it as the
//! agent's design under the usual ask-first rules
//! ([`AgentService::opens_unasked`]); otherwise the request card offers to
//! show it. The user pins notes to it as to any design.
//!
//! The request is answered on its card ([`super::requests`]): **Approve
//! plan** (`approvePlan`, the only answer that allows it: never `allow`, a
//! rule or the phone) or **Keep planning** (`deny`), which carries the
//! user's reply and the plan's unsent notes to the agent in the denial.
//! Nothing in the design window answers it.
//!
//! The page is made from the plan as the conversation shows a reply
//! ([`render_plain`]): the text escaped, only safe links, raw HTML as text,
//! bounded. Each block has a stable id (`b0`, `b1`, …), so a note's
//! selector stays readable and, across revisions of the plan, pinned where
//! the plan did not move. The page takes strata's theme from the
//! `--strata-*` variables the viewer sets.

use std::path::{Component, Path, PathBuf};

use strata_ipc::RpcError;

use super::design::{records, write_tree_file, Resolved};
use super::messages::markdown::{render_plain, Block, Kind};
use super::{now_ms, AgentService, Inner};
use strata_base::markup::escape;

/// Where a plan's page goes, relative to the worktree.
pub const PLAN_PATH: &str = ".strata/design/plan.html";
const PLAN_DIR: &str = ".strata/design";
const PLAN_FILE: &str = "plan.html";
/// A plan's title, at most this many characters.
const MAX_TITLE: usize = 80;

/// A plan's title: its first heading, else its first line, without a
/// heading's `#`s or a leading `Plan:`; "Plan" for none.
pub fn title(plan: &str) -> String {
    let first = plan
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with('#'))
        .or_else(|| plan.lines().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or("");
    let text = first.trim_start_matches('#').trim();
    let text = super::messages::text::clean_input(text);
    let text = text.trim();
    let text = text.strip_prefix("Plan:").map(str::trim).unwrap_or(text);
    if text.is_empty() {
        return "Plan".to_owned();
    }
    let mut out: String = text.chars().take(MAX_TITLE).collect();
    if text.chars().count() > MAX_TITLE {
        out.push('…');
    }
    out
}

const STYLE: &str = r#"
:root { color-scheme: dark light; }
body {
  margin: 0; padding: 20px 28px 48px;
  background: var(--strata-background, #1e1e2e);
  color: var(--strata-text, #cdd6f4);
  font-family: var(--strata-font-sans, system-ui, sans-serif);
  font-size: var(--strata-font-size, 14px);
  line-height: 1.55;
}
main { max-width: 860px; }
#banner {
  color: var(--strata-text-3, #7f849c); font-size: .88em;
  border-bottom: 1px solid var(--strata-border, #45475a);
  padding-bottom: 8px; margin: 0 0 16px;
}
#banner b { color: var(--strata-text-2, #bac2de); font-weight: 600; }
#banner .cut { color: var(--strata-warning, #f9e2af); }
.b { position: relative; margin: 0 0 .6em; }
.b > p, .b > h1, .b > h2, .b > h3, .b > h4, .b > h5, .b > h6, .b > pre, .b > table { margin: 0; }
.b > h1 { font-size: 1.6em; } .b > h2 { font-size: 1.3em; } .b > h3 { font-size: 1.12em; }
.b > h4, .b > h5, .b > h6 { font-size: 1em; }
.b > h1, .b > h2, .b > h3 { margin-top: .9em; }
.m { position: absolute; left: -1.6em; width: 1.4em; text-align: right; color: var(--strata-text-3, #7f849c); }
.quote { border-left: 3px solid var(--strata-border, #45475a); padding-left: .8em; color: var(--strata-text-2, #bac2de); }
code, pre { font-family: var(--strata-font-mono, ui-monospace, monospace); font-size: .92em; }
code { background: var(--strata-surface, #313244); padding: 1px 5px; border-radius: var(--strata-radius-chip, 4px); }
pre { background: var(--strata-surface, #313244); padding: 10px 12px; border-radius: var(--strata-radius-row, 6px); overflow-x: auto; white-space: pre; }
pre code { background: none; padding: 0; }
a { color: var(--strata-accent, #89b4fa); }
table { border-collapse: collapse; }
th, td { border: 1px solid var(--strata-border, #45475a); padding: 4px 8px; }
th { background: var(--strata-surface, #313244); }
hr { border: 0; border-top: 1px solid var(--strata-border, #45475a); }
"#;

/// The plan's page: a self-contained HTML file in strata's theme.
/// `truncated`: the host cut the plan short, and the page says so.
pub fn page(plan: &str, truncated: bool) -> String {
    let title = format!("Plan: {}", title(plan));
    let mut out = String::with_capacity(plan.len() * 2 + 4096);
    out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>");
    out.push_str(&escape(&title));
    out.push_str("</title>\n<style>");
    out.push_str(STYLE);
    out.push_str("</style>\n</head>\n<body>\n<main>\n<p id=\"banner\"><b>The agent's plan.</b> Pin notes, then answer in the agent window: Keep planning sends them with your reply; Approve plan lets it start.");
    if truncated {
        out.push_str(" <span class=\"cut\">The plan was cut short to show here; the agent has all of it.</span>");
    }
    out.push_str("</p>\n");
    for (i, block) in render_plain(plan).iter().enumerate() {
        push_block(&mut out, i, block);
    }
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

fn push_block(out: &mut String, i: usize, block: &Block) {
    // In lists and quotes: inset, the quote marked.
    let inset = block.indent as f64 * 1.6 + block.quote.saturating_sub(1) as f64 * 1.0;
    out.push_str(&format!(
        "<div class=\"b{}\" id=\"b{i}\"",
        if block.quote > 0 { " quote" } else { "" }
    ));
    if inset > 0.0 {
        out.push_str(&format!(" style=\"margin-left:{inset}em\""));
    }
    out.push('>');
    if !block.marker.is_empty() {
        out.push_str("<span class=\"m\">");
        out.push_str(&escape(&block.marker));
        out.push_str("</span>");
    }
    // Markup is the safe subset `render_plain` writes (escaped text and a
    // few closed tags), which is HTML as it is.
    match &block.kind {
        Kind::Paragraph { markup } => {
            out.push_str("<p>");
            out.push_str(markup);
            out.push_str("</p>");
        }
        Kind::Heading { level, markup } => {
            let level = (*level).clamp(1, 6);
            out.push_str(&format!("<h{level}>{markup}</h{level}>"));
        }
        Kind::Code { text, .. } => {
            out.push_str("<pre><code>");
            out.push_str(&escape(text));
            out.push_str("</code></pre>");
        }
        Kind::Table {
            align,
            header,
            rows,
        } => {
            let cell = |out: &mut String, tag: &str, col: usize, markup: &str| {
                match align.get(col).copied().filter(|a| !a.is_empty()) {
                    Some(a) => out.push_str(&format!("<{tag} style=\"text-align:{a}\">")),
                    None => out.push_str(&format!("<{tag}>")),
                }
                out.push_str(markup);
                out.push_str(&format!("</{tag}>"));
            };
            out.push_str("<table><thead><tr>");
            for (col, h) in header.iter().enumerate() {
                cell(out, "th", col, h);
            }
            out.push_str("</tr></thead><tbody>");
            for row in rows {
                out.push_str("<tr>");
                for (col, c) in row.iter().enumerate() {
                    cell(out, "td", col, c);
                }
                out.push_str("</tr>");
            }
            out.push_str("</tbody></table>");
        }
        Kind::Rule {} => out.push_str("<hr>"),
    }
    out.push_str("</div>\n");
}

impl AgentService {
    /// Writes the plan request `request`'s page and shows it as its agent's
    /// design, if the ask-first rules let it open unasked; else the card
    /// offers to show it. Anything that goes wrong is logged: the card
    /// still answers the plan, and shows it as text.
    pub async fn show_plan(&self, request: i64) {
        // Design mode: the agent's design is the plan. One it changed since
        // it was last opened opens again first, so the user never approves
        // a design they have not seen.
        if self.reopen_design(request).await {
            return;
        }
        let _page = self.plan_page.lock().await;
        let agent = {
            let inner = self.lock();
            let Some(r) = inner.requests.get(&request).filter(|r| r.waits()) else {
                return;
            };
            // Nothing to show, or a newer plan has the page.
            if r.plan_text().is_none() || Self::waiting_plan(&inner, &r.agent) != Some(request) {
                return;
            }
            // Design mode: the agent's own design is what it asks to have
            // approved, and stays shown (or closed, if the user just closed
            // it); no page is made of the plan.
            let own = inner
                .designs
                .get(&r.agent)
                .is_some_and(|d| d.path != PLAN_PATH);
            if own || r.closed_design.is_some() {
                return;
            }
            r.agent.clone()
        };
        let resolved = match self.write_plan_page(&agent, request).await {
            Ok(resolved) => resolved,
            Err(err) => {
                tracing::warn!("{agent}: the plan is not shown: {}", err.message);
                return;
            }
        };
        let mut inner = self.lock();
        // Answered or gone while the page was written: nothing to show.
        if !inner.requests.get(&request).is_some_and(|r| r.waits()) {
            return;
        }
        if let Err(err) = self.check_owner(&inner, &agent, &resolved.rel) {
            tracing::info!("{agent}: the plan is not shown: {}", err.message);
            return;
        }
        // In focus, another file of its own would open in place of its
        // design; the plan does not drop that design's unsent notes.
        let notes_left = inner
            .designs
            .get(&agent)
            .is_some_and(|d| d.path != resolved.rel && d.notes.iter().any(|n| n.sent_at.is_none()));
        if notes_left || !Self::opens_unasked(&inner, &agent, &resolved.rel) {
            tracing::info!("{agent}: the plan waits to be shown from its card");
            return;
        }
        let now = now_ms();
        match self.open_resolved_locked(&mut inner, &agent, resolved, now) {
            Ok(_) => {
                drop(inner);
                self.ensure_viewer(now);
            }
            Err(err) => tracing::warn!("{agent}: cannot show the plan: {}", err.message),
        }
    }
}

impl AgentService {
    /// The plan of `agent` that waits and whose page [`PLAN_PATH`] is: the
    /// newest with a text, else the newest.
    pub(super) fn waiting_plan(inner: &Inner, agent: &str) -> Option<i64> {
        inner
            .requests
            .values()
            .filter(|r| r.agent == agent && r.is_plan() && r.waits())
            .max_by_key(|r| (r.plan_text().is_some(), r.id))
            .map(|r| r.id)
    }

    /// `path` checked as a design of `id` to show it. While a plan of its
    /// waits, [`PLAN_PATH`] is written from that plan first, whatever is
    /// there: a page from an earlier round, or one that could not be
    /// written over, must not pass for it. An error then shows nothing.
    /// The caller holds `plan_page` until the page is shown.
    pub(super) async fn resolve_to_show(&self, id: &str, path: &str) -> Result<Resolved, RpcError> {
        let waiting = {
            let mut inner = self.lock();
            match Self::waiting_plan(&inner, id) {
                Some(request) => Some((request, Self::design_worktree(&mut inner, id)?)),
                None => None,
            }
        };
        let Some((request, tree)) = waiting else {
            return self.resolve_design(id, path).await;
        };
        // By its name first: the page may not be there yet. Then as
        // resolved, however it was spelled.
        if !names_plan(&tree, path) {
            let resolved = self.resolve_design(id, path).await?;
            if resolved.rel != PLAN_PATH {
                return Ok(resolved);
            }
        }
        self.write_plan_page(id, request).await
    }

    /// Writes the page of `agent`'s waiting plan `request`, to be shown.
    async fn write_plan_page(&self, agent: &str, request: i64) -> Result<Resolved, RpcError> {
        let (plan, truncated, tree) = {
            let mut inner = self.lock();
            let Some(r) = inner.requests.get(&request).filter(|r| r.waits()) else {
                return Err(RpcError::invalid_params("the plan was answered meanwhile"));
            };
            let Some(plan) = r.plan_text().map(str::to_owned) else {
                return Err(RpcError::invalid_params(
                    "the plan that waits has no text to show",
                ));
            };
            let truncated = r.truncated;
            let tree = Self::design_worktree(&mut inner, agent)?;
            // Another session's page in the same worktree is not written
            // over: refused before the file is touched, not after.
            self.check_owner(&inner, agent, PLAN_PATH)?;
            (plan, truncated, tree)
        };
        tokio::task::spawn_blocking(move || write_plan(tree, &plan, truncated))
            .await
            .map_err(|err| RpcError::internal(format!("writing the plan failed: {err}")))?
            .map_err(|err| RpcError::internal(format!("cannot write {PLAN_PATH}: {err}")))?;
        let resolved = self.resolve_design(agent, PLAN_PATH).await?;
        Ok(Resolved {
            plan: Some(request),
            ..resolved
        })
    }
}

/// Whether `path`, relative to `tree` or absolute in it, is [`PLAN_PATH`].
fn names_plan(tree: &Path, path: &str) -> bool {
    let path = Path::new(path);
    path.strip_prefix(tree)
        .unwrap_or(path)
        .components()
        .filter(|c| *c != Component::CurDir)
        .eq(Path::new(PLAN_PATH).components())
}

impl AgentService {
    /// Before the plan request `request` is shown: opens its agent's design
    /// again as a new revision if the agent changed the file since it was
    /// last opened, as `design_open` would (its unsent notes stay). The
    /// design is the agent's open one; with none open, the newest of the
    /// agent's own design records (not the plan's page) whose file changed
    /// since it was last opened, or since the user last dismissed a request
    /// for it. A page the agent never opened is never offered: in a shared
    /// worktree it may be another session's. Nothing is guessed in place of
    /// an open design (none is hidden, and an open plan page is left to
    /// [`Self::show_plan`]) or of a design request the agent made. Under the
    /// usual ask-first rules ([`AgentService::opens_unasked`]): otherwise
    /// the user is asked to open it (a design request). True when the
    /// design is now open, so the plan needs no page of its own.
    async fn reopen_design(&self, request: i64) -> bool {
        let found = {
            let mut inner = self.lock();
            let Some(r) = inner
                .requests
                .get(&request)
                .filter(|r| r.waits() && r.is_plan())
                .cloned()
            else {
                return false;
            };
            let Ok(tree) = Self::design_worktree(&mut inner, &r.agent) else {
                return false;
            };
            // A design request the agent made waits on the user: nothing is
            // guessed in its place.
            if Self::design_request(&inner, &r.agent).is_some() {
                return false;
            }
            let open = inner
                .designs
                .get(&r.agent)
                .map(|d| (d.path.clone(), d.last_opened_at));
            if open.as_ref().is_some_and(|(path, _)| path == PLAN_PATH) {
                return false;
            }
            // Each page to look at, and when the user last saw it: the open
            // design, else the agent's own records (opened, or dismissed
            // since).
            let pages = match &open {
                Some(page) => vec![page.clone()],
                None => match records(&self.store.conn(), Some(&r.agent)) {
                    Ok(records) => records
                        .into_iter()
                        .filter(|record| record.path != PLAN_PATH)
                        .map(|record| {
                            let dismissed = inner
                                .design_dismissed
                                .get(&(r.agent.clone(), record.path.clone()))
                                .copied()
                                .unwrap_or(0);
                            let seen = record.last_opened_at.max(dismissed);
                            (record.path, seen)
                        })
                        .collect(),
                    Err(err) => {
                        tracing::warn!("{}: cannot read its designs: {err}", r.agent);
                        return false;
                    }
                },
            };
            (r.agent, r.session, tree, open, pages)
        };
        let (agent, session, tree, open, pages) = found;
        let changed = tokio::task::spawn_blocking(move || newest_changed(&tree, pages))
            .await
            .ok()
            .flatten();
        let Some(path) = changed else {
            return false;
        };
        let resolved = match self.resolve_design(&agent, &path).await {
            Ok(resolved) => resolved,
            Err(err) => {
                tracing::info!("{agent}: the design is not reopened: {}", err.message);
                return false;
            }
        };
        let mut inner = self.lock();
        // Answered meanwhile, or the design opened, closed or changed: what
        // was judged no longer holds.
        let now_open = inner
            .designs
            .get(&agent)
            .map(|d| (d.path.clone(), d.last_opened_at));
        if !inner.requests.get(&request).is_some_and(|r| r.waits())
            || now_open != open
            || Self::design_request(&inner, &agent).is_some()
        {
            return false;
        }
        if let Err(err) = self.check_owner(&inner, &agent, &resolved.rel) {
            tracing::info!("{agent}: the design is not reopened: {}", err.message);
            return false;
        }
        let now = now_ms();
        if Self::opens_unasked(&inner, &agent, &resolved.rel) {
            tracing::info!("{agent}: the design changed before its plan; it opens again");
            return match self.open_resolved_locked(&mut inner, &agent, resolved, now) {
                Ok(_) => {
                    drop(inner);
                    self.ensure_viewer(now);
                    true
                }
                Err(err) => {
                    tracing::warn!("{agent}: cannot reopen the design: {}", err.message);
                    false
                }
            };
        }
        if let Err(err) = self.ask_design_locked(&mut inner, &agent, &session, &resolved.rel, now) {
            tracing::warn!("{agent}: cannot ask to open the design: {}", err.message);
        }
        false
    }
}

/// A file's modification time, in ms since the epoch.
fn modified_ms(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

/// Of `pages` (each relative to the worktree, with when the user last saw
/// it), the one modified most recently after it was seen, if any. A page
/// that is not a regular file (a symlink among them) is passed over.
fn newest_changed(tree: &Path, pages: Vec<(String, i64)>) -> Option<String> {
    pages
        .into_iter()
        .filter_map(|(path, seen)| {
            let full = tree.join(&path);
            if !std::fs::symlink_metadata(&full).ok()?.is_file() {
                return None;
            }
            let modified = modified_ms(&full)?;
            (modified > seen).then_some((modified, path))
        })
        .max()
        .map(|(_, path)| path)
}

fn write_plan(tree: PathBuf, plan: &str, truncated: bool) -> std::io::Result<()> {
    write_tree_file(&tree, PLAN_DIR, PLAN_FILE, page(plan, truncated).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_come_from_the_first_heading_or_line() {
        assert_eq!(title("# Persist drafts\n\n1. a"), "Persist drafts");
        assert_eq!(title("intro\n## Plan: Persist drafts"), "Persist drafts");
        assert_eq!(title("Just do **it**\nmore"), "Just do **it**");
        assert_eq!(title("   \n\n"), "Plan");
        assert_eq!(title("#"), "Plan");
        let long = format!("# {}", "x".repeat(200));
        assert_eq!(title(&long).chars().count(), MAX_TITLE + 1);
    }

    #[test]
    fn the_page_is_themed_escaped_and_ids_each_block() {
        let html = page(
            "# A <plan>\n\nStep <script>alert(1)</script> & go\n\n- one\n- two\n\n```sh\nrm -rf </pre>\n```\n\n[x](javascript:alert(1))\n\n<img src=x onerror=alert(1)>",
            false,
        );
        assert!(
            html.contains("<title>Plan: A &lt;plan&gt;</title>"),
            "{html}"
        );
        assert!(html.contains("var(--strata-background"));
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        assert!(!html.contains("javascript:alert(1)\""), "{html}");
        assert!(html.contains("rm -rf &lt;/pre&gt;"), "{html}");
        assert!(html.contains("id=\"b0\""));
        assert!(html.contains("<span class=\"m\">•</span>"), "{html}");
        assert!(!html.contains("cut short"));
        assert!(page("x", true).contains("cut short"));
        // Its title reads back as a design's would.
        assert_eq!(super::super::design::html_title(&html), "Plan: A <plan>");
    }

    #[test]
    fn a_plan_is_written_into_the_worktree_never_through_a_symlink() {
        let tree = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();
        std::fs::create_dir_all(tree.path().join(".strata/design")).unwrap();
        std::os::unix::fs::symlink(&victim, tree.path().join(PLAN_PATH)).unwrap();
        write_plan(tree.path().to_owned(), "# Hi", false).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        let written = std::fs::read_to_string(tree.path().join(PLAN_PATH)).unwrap();
        assert!(written.contains("<title>Plan: Hi</title>"));
        assert!(!tree.path().join(PLAN_PATH).is_symlink());

        // A .strata that is a symlink out of the worktree is refused.
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), other.path().join(".strata")).unwrap();
        assert!(write_plan(other.path().to_owned(), "# Hi", false).is_err());
    }
}
