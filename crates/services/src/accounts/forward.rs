//! [`Store`] for [`MultiAccountStore`], forwarded to `MultiAccountInner`.
//!
//! Every method `MultiAccountInner` overrides needs a line here: one left out
//! silently answers with the trait's default for every account store.

use std::future::Future;
use std::pin::Pin;

use super::*;

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

macro_rules! fwd_sync {
    ($(fn $name:ident(&self $(, $arg:ident : $ty:ty)*) -> $ret:ty;)*) => {
        $(
            fn $name(&self $(, $arg: $ty)*) -> $ret {
                <MultiAccountInner as Store>::$name(&self.inner $(, $arg)*)
            }
        )*
    };
}

macro_rules! fwd_async {
    ($(fn $name:ident<$($lt:lifetime),*>(&'a self $(, $arg:ident : $ty:ty)*) -> $ret:ty;)*) => {
        $(
            fn $name<'a, $($lt,)* 't>(&'a self $(, $arg: $ty)*) -> BoxFut<'t, $ret>
            where
                'a: 't,
                $($lt: 't,)*
                Self: 't,
            {
                <MultiAccountInner as Store>::$name(&self.inner $(, $arg)*)
            }
        )*
    };
}

/// Forward every [`Store`] method directly to the non-generic
/// `MultiAccountInner` without `#[async_trait]`, avoiding per-store
/// monomorphized async state machines.
impl<S: Store> Store for MultiAccountStore<S> {
    fwd_sync! {
        fn runner(&self) -> Runner;
        fn descriptor(&self) -> irori_core::StoreDescriptor;
        fn manages_installs(&self) -> bool;
        fn user(&self) -> Option<UserInfo>;
        fn auto_login_authorized(&self) -> bool;
        fn login_flow(&self) -> LoginFlow;
        fn accounts(&self) -> Vec<StoreAccount>;
        fn can_add_account(&self) -> bool;
        fn account_login_flow(&self, slot: Option<&str>) -> LoginFlow;
        fn game_account(&self, app_name: &str) -> Option<UserInfo>;
        fn game_owners(&self) -> HashMap<String, Vec<String>>;
        fn games(&self) -> Vec<Arc<GameInfo>>;
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>>;
        fn remote_cover_url(&self, app_name: &str) -> Option<String>;
        fn supports_executable_picker(&self) -> bool;
        fn supports_cloud_saves(&self) -> bool;
        fn remote_play_count(&self, app_name: &str) -> Option<u32>;
        fn refresh_status(&self, result: &Result<()>) -> SourceState;
    }

    fwd_async! {
        fn init<>(&'a self) -> Result<()>;
        fn login<'b>(&'a self, input: &'b str) -> Result<UserInfo>;
        fn logout<>(&'a self) -> Result<()>;
        fn set_active<>(&'a self, active: bool) -> Result<()>;
        fn account_login<'b, 'c>(&'a self, slot: Option<&'b str>, input: &'c str) -> Result<UserInfo>;
        fn account_logout<'b>(&'a self, slot: &'b str) -> Result<()>;
        fn refresh_account<'b>(&'a self, slot: &'b str, full: bool) -> Result<()>;
        fn refresh<>(&'a self, full: bool) -> Result<()>;
        fn rescan_local<>(&'a self) -> Result<bool>;
        fn extra_info<'b>(&'a self, app_name: &'b str) -> Result<ExtraInfo>;
        fn install_info<'b, 'c>(&'a self, app_name: &'b str, platform: InstallPlatform, query: &'c InstallInfoQuery) -> Result<InstallInfo>;
        fn updatable_games<>(&'a self) -> Result<Vec<String>>;
        fn install<'b, 'c>(&'a self, app_name: &'b str, request: &'c InstallRequest, ctx: OpContext) -> Result<Outcome>;
        fn update<'b, 'c>(&'a self, app_name: &'b str, request: &'c UpdateRequest, ctx: OpContext) -> Result<Outcome>;
        fn repair<'b>(&'a self, app_name: &'b str, ctx: OpContext) -> Result<Outcome>;
        fn uninstall<'b>(&'a self, app_name: &'b str, args: RemoveArgs) -> Result<()>;
        fn import<'b, 'c>(&'a self, app_name: &'b str, path: &'c Path, platform: InstallPlatform) -> Result<()>;
        fn set_install_path<'b, 'c>(&'a self, app_name: &'b str, path: &'c Path) -> Result<()>;
        fn forget_install<'b>(&'a self, app_name: &'b str) -> Result<()>;
        fn set_version_pinned<'b>(&'a self, app_name: &'b str, pinned: bool) -> Result<()>;
        fn executable_candidates<'b>(&'a self, app_name: &'b str) -> Result<Vec<irori_core::ExecutableCandidate>>;
        fn set_executable<'b>(&'a self, app_name: &'b str, executable: Option<String>) -> Result<()>;
        fn is_available<'b>(&'a self, app_name: &'b str) -> bool;
        fn default_save_path<'b, 'c>(&'a self, app_name: &'b str, prefix: Option<&'c Path>) -> Result<String>;
        fn sync_saves<'b, 'c>(&'a self, app_name: &'b str, direction: SyncDirection, save_path: &'c str, ctx: OpContext) -> Result<String>;
        fn launch_options<'b, 'c>(&'a self, app_name: &'b str, settings: &'c irori_core::GameSettings) -> Result<Vec<LaunchOption>>;
        fn save_states<'b, 'c>(&'a self, app_name: &'b str, settings: &'c irori_core::GameSettings) -> Result<Vec<irori_core::SaveState>>;
        fn download_cloud_saves<'b, 'c, 'd>(&'a self, app_name: &'b str, save_path: &'c str, dest: &'d Path, ctx: OpContext) -> Result<Option<Vec<CloudSaveLocation>>>;
        fn set_play_status<'b>(&'a self, app_name: &'b str, status: Option<PlayStatus>) -> Result<()>;
        fn wishlist<'b>(&'a self, known: &'b HashSet<String>) -> Result<(Vec<WishlistGame>, usize)>;
        fn delegates_launch<'b, 'c>(&'a self, app_name: &'b str, settings: &'c irori_core::GameSettings, offline: bool) -> bool;
        fn can_delegate_launch<'b>(&'a self, app_name: &'b str) -> bool;
        fn launch<'b, 'c>(&'a self, app_name: &'b str, request: &'c LaunchRequest, ctx: OpContext) -> Result<LaunchPlan>;
        fn after_exit<'b>(&'a self, app_name: &'b str, played_secs: u64) -> Result<()>;
        fn achievements<'b, 'c>(&'a self, app_name: &'b str, language: &'c str) -> Result<Vec<Achievement>>;
        fn achievement_summaries<'b>(&'a self, app_names: &'b [String]) -> Result<HashMap<String, irori_core::AchievementSummary>>;
        fn forget_achievements<'b>(&'a self, app_name: &'b str) -> ();
        fn achievement_signal<'b>(&'a self, app_name: &'b str) -> irori_core::AchievementSignal;
        fn remote_playtime<>(&'a self) -> Result<HashMap<String, u64>>;
        fn remote_last_played<>(&'a self) -> Result<HashMap<String, String>>;
        fn extras<'b>(&'a self, app_name: &'b str) -> Result<Vec<ExtraFile>>;
        fn extra_url<'b, 'c>(&'a self, app_name: &'b str, file: &'c ExtraFile) -> Result<(String, String)>;
    }
}
