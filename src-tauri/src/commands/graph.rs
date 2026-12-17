//! Knowledge Graph read command.

use dtm_core::records::KnowledgeGraph;
use dtm_runtime::KnowledgeGraphQuery;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub fn get_knowledge_graph(
    state: State<'_, AppState>,
    query: KnowledgeGraphQuery,
) -> CommandResult<KnowledgeGraph> {
    Ok(state.runtime()?.knowledge_graph(&query)?)
}
