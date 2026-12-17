//! Association of activity with registered projects (pure logic).
//!
//! * Paths (file events, Git repositories) belong to the project whose root
//!   contains them; the deepest root wins.
//! * Window titles belong to a project when they contain the project's name
//!   or root folder name as a whole word (e.g. an editor title
//!   `"main.rs - my-app - Editor"` matches a project rooted at `…\my-app`).
//!   Names shorter than 3 characters are ignored to avoid false matches.
//!   This is a heuristic and is documented as such.

use dtm_core::records::ProjectRecord;
use dtm_privacy::paths;

#[derive(Debug, Clone)]
struct Entry {
    id: i64,
    root_key: String,
    tokens: Vec<String>,
}

/// Matches paths and titles to projects.
#[derive(Debug, Clone, Default)]
pub struct ProjectMatcher {
    entries: Vec<Entry>,
}

const MIN_TOKEN_CHARS: usize = 3;

impl ProjectMatcher {
    pub fn new(projects: &[ProjectRecord]) -> Self {
        let mut entries: Vec<Entry> = projects
            .iter()
            .map(|p| {
                let root_key = paths::normalize(&p.root_path);
                let folder = root_key.rsplit('/').next().unwrap_or("").to_owned();
                let mut tokens = vec![p.name.trim().to_lowercase(), folder];
                tokens.retain(|t| t.chars().count() >= MIN_TOKEN_CHARS);
                tokens.dedup();
                Entry {
                    id: p.id,
                    root_key,
                    tokens,
                }
            })
            .collect();
        // Deepest roots first so nested projects win.
        entries.sort_by_key(|e| std::cmp::Reverse(e.root_key.len()));
        Self { entries }
    }

    /// Project containing `path`.
    pub fn match_path(&self, path: &str) -> Option<i64> {
        self.entries
            .iter()
            .find(|e| paths::is_within(path, &e.root_key))
            .map(|e| e.id)
    }

    /// Project mentioned in a window title.
    pub fn match_title(&self, title: &str) -> Option<i64> {
        let title = title.to_lowercase();
        self.entries
            .iter()
            .find(|e| e.tokens.iter().any(|t| contains_word(&title, t)))
            .map(|e| e.id)
    }
}

/// Whether `needle` occurs in `haystack` delimited by non-alphanumerics.
fn contains_word(haystack: &str, needle: &str) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    haystack.match_indices(needle).any(|(i, m)| {
        let before = haystack[..i].chars().next_back();
        let after = haystack[i + m.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

#[cfg(test)]
mod tests {
    use dtm_core::time::Timestamp;

    use super::*;

    fn project(id: i64, name: &str, root: &str) -> ProjectRecord {
        ProjectRecord {
            id,
            name: name.into(),
            root_path: root.into(),
            git_path: None,
            created_at: Timestamp(0),
        }
    }

    #[test]
    fn paths_match_deepest_root() {
        let m = ProjectMatcher::new(&[
            project(1, "Outer", "C:\\example\\work"),
            project(2, "Inner", "C:\\example\\work\\inner"),
        ]);
        assert_eq!(m.match_path("C:/example/work/a.txt"), Some(1));
        assert_eq!(m.match_path("c:\\EXAMPLE\\work\\inner\\b.rs"), Some(2));
        assert_eq!(m.match_path("C:/example/workshop/c.txt"), None);
    }

    #[test]
    fn titles_match_whole_words() {
        let m = ProjectMatcher::new(&[project(1, "Example App", "C:/example/example-app")]);
        assert_eq!(m.match_title("main.rs - example-app - Editor"), Some(1));
        assert_eq!(m.match_title("Notes about Example App"), Some(1));
        assert_eq!(m.match_title("example-apparatus"), None);
        assert_eq!(m.match_title("unrelated"), None);
    }

    #[test]
    fn short_names_are_ignored() {
        let m = ProjectMatcher::new(&[project(1, "x", "C:/example/ab")]);
        assert_eq!(m.match_title("x ab"), None);
        assert_eq!(m.match_path("C:/example/ab/f"), Some(1));
    }
}
