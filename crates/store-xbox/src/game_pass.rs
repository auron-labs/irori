//! The PC Game Pass part of the library, and why it may be missing.

use std::collections::BTreeMap;

use irori_core::SourceReason;

use crate::XboxStore;
use crate::library::Access;

impl XboxStore {
    /// A membership that couldn't be checked leaves out the Game Pass games
    /// the library had.
    pub(super) fn membership_gap(&self, membership: &serde_json::Value) -> Option<SourceReason> {
        let state = self.state.read();
        // Still missing since an earlier fetch dropped them from the library.
        let expected = state.game_pass_missing.is_some() || state.has_game_pass;
        (membership["status"] == "unknown" && expected).then_some(SourceReason::GamePassMembership)
    }

    /// Add every PC Game Pass game to `access`. A catalog that fails keeps
    /// the owned games and is remembered for the refresh status.
    pub(super) async fn add_pc_game_pass(
        &self,
        access: &mut BTreeMap<String, Access>,
        market: &str,
    ) {
        let list = irori_msstore_api::catalog::GamePassList::AllPc;
        let missing = match self.api().game_pass(list, market).await {
            Ok(ids) => {
                for id in ids {
                    access.entry(id).or_insert(Access::GamePass);
                }
                None
            }
            Err(e) => {
                tracing::warn!("PC Game Pass catalog unavailable: {e:#}");
                Some(SourceReason::GamePassCatalog)
            }
        };
        self.state.write().game_pass_missing = missing;
    }
}
