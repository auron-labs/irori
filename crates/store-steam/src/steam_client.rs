//! Steam client controls: compatibility tools, launch options, closing and
//! silently restarting the Steam client.

use anyhow::Result;

use crate::{CompatToolState, LaunchOptionsState, SteamStore, client, compat};

impl SteamStore {
    /// The Steam Play compatibility tools installed and the one Steam runs
    /// `app_name` with. Steam Play is Linux's; elsewhere the list is what
    /// the folders hold, usually nothing.
    pub async fn compat_tools(&self, app_name: &str) -> Result<CompatToolState> {
        compat::state(&self.steam_dir(), app_name).await
    }

    /// Make Steam run `app_name` with the compatibility tool named `tool`
    /// (a [`CompatTool::name`]), or with Steam's default for `None`. Only
    /// that game's entry of Steam's settings changes. Fails with
    /// [`SteamRunning`] while Steam runs: Steam would overwrite the change.
    pub async fn set_compat_tool(&self, app_name: &str, tool: Option<&str>) -> Result<()> {
        compat::set_compat_tool(&self.steam_dir(), app_name, tool).await
    }

    /// The game's launch options in Steam (the account's `localconfig.vdf`)
    /// and whether they can be changed now.
    pub async fn launch_options(&self, app_name: &str) -> Result<LaunchOptionsState> {
        let steamid = self.session_for_app(app_name).map(|s| s.steamid);
        compat::launch_options_state(&self.steam_dir(), steamid, app_name).await
    }

    /// Set the game's launch options in Steam to `line`, or clear them for
    /// `None`. Only that value of Steam's account settings changes. Fails
    /// with [`SteamRunning`] while Steam runs: Steam would overwrite it.
    pub async fn set_launch_options(&self, app_name: &str, line: Option<String>) -> Result<()> {
        let steamid = self.session_for_app(app_name).map(|s| s.steamid);
        compat::set_launch_options(&self.steam_dir(), steamid, app_name, line).await
    }

    /// Ask the Steam client to close, and wait until it has. Games Steam
    /// runs close with it, so ask the user first.
    pub async fn close_steam(&self) -> Result<()> {
        compat::close_steam(&self.steam_dir()).await
    }

    /// Start the Steam client silently in the background (`-silent`) so it
    /// returns to the system tray without opening a window or stealing focus.
    pub async fn relaunch_steam_silent(&self) -> Result<()> {
        let Some(steam) = client::steam_program(&self.steam_dir()).await else {
            return Ok(());
        };
        self.opener.open_direct(&steam.arg("-silent")).await
    }
}
