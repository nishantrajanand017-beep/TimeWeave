//! Knowledge Graph queries: validated wrappers over `dtm_storage::graph`.

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::records::{GraphNodeKind, KnowledgeGraph};
use dtm_core::time::Timestamp;
use dtm_core::validation;
use dtm_storage::GraphFilter;
use serde::{Deserialize, Serialize};

use crate::timeline::MAX_SEARCH_CHARS;
use crate::{MAX_RANGE_MS, Runtime, lock};

/// Default maximum nodes returned per category.
pub const DEFAULT_NODES_PER_KIND: i64 = 30;
/// Maximum nodes returned per category in a single request.
pub const MAX_NODES_PER_KIND: i64 = 200;
/// Maximum length of a node id used for progressive expansion.
pub const MAX_NODE_ID_CHARS: usize = 2_200;

/// Filter sent by the frontend for Knowledge Graph queries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KnowledgeGraphQuery {
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub categories: Vec<GraphNodeKind>,
    pub search: Option<String>,
    pub focus_node_id: Option<String>,
    pub include_connected: bool,
    pub limit_per_kind: Option<i64>,
}

impl KnowledgeGraphQuery {
    pub(crate) fn validate(&self) -> CoreResult<GraphFilter> {
        let (start, end) = match (self.start, self.end) {
            (Some(s), Some(e)) => {
                let (s, e) = validation::time_range(s, e, MAX_RANGE_MS)?;
                (Some(Timestamp(s)), Some(Timestamp(e)))
            }
            (None, None) => (None, None),
            _ => {
                return Err(CoreError::invalid(
                    "start",
                    "give both start and end, or neither",
                ));
            }
        };
        if self.categories.len() > 20 {
            return Err(CoreError::invalid("categories", "too many categories"));
        }
        let search = self
            .search
            .as_deref()
            .map(|s| validation::bounded_text("search", s, MAX_SEARCH_CHARS))
            .transpose()?
            .filter(|s| !s.is_empty());
        let focus_node_id = self
            .focus_node_id
            .as_deref()
            .map(|id| validation::bounded_text("focus_node_id", id, MAX_NODE_ID_CHARS))
            .transpose()?
            .filter(|id| !id.is_empty());
        let lim = self.limit_per_kind.unwrap_or(DEFAULT_NODES_PER_KIND);
        let limit_per_kind = u32::try_from(validation::in_range(
            "limit_per_kind",
            lim,
            1,
            MAX_NODES_PER_KIND,
        )?)
        .map_err(|_| CoreError::invalid("limit_per_kind", "out of range"))?;

        Ok(GraphFilter {
            start,
            end,
            categories: self.categories.clone(),
            search,
            focus_node_id,
            include_connected: self.include_connected,
            limit_per_kind,
        })
    }
}

impl Runtime {
    /// Return a bounded Knowledge Graph slice built from stored SQLite records.
    pub fn knowledge_graph(&self, query: &KnowledgeGraphQuery) -> CoreResult<KnowledgeGraph> {
        let filter = query.validate()?;
        lock(&self.db).knowledge_graph(&filter, Timestamp::now())
    }
}
