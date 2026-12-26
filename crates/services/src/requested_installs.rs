//! Installs the user sent to this computer from elsewhere, through a store
//! ([`irori_core::Store::requested_installs`]): queued after a library
//! refresh, with the store told how each ends.

use irori_core::{GameId, Runner};

use crate::Backend;

impl Backend {
    /// Queue what `runner`'s store was sent. Nobody is at the keyboard, so
    /// the hours and the metered-connection rule of automatic updates hold
    /// these back too; the store keeps them until a later refresh. Only the
    /// app takes them, not a command-line run beside it.
    pub(crate) async fn queue_requested_installs(&self, runner: Runner) {
        let Some(store) = self.store(&runner).filter(|s| s.is_logged_in()) else {
            return;
        };
        if !self.interactive || self.auto_update_hold(&self.settings.app()).await.is_some() {
            return;
        }
        let apps = match store.requested_installs().await {
            Ok(apps) => apps,
            Err(e) => {
                tracing::warn!("{} requested installs: {e:#}", runner.store_name());
                return;
            }
        };
        for app in apps {
            let id = GameId::new(runner.clone(), app);
            if self.is_queued(&id) {
                continue;
            }
            if let Err(e) = self.install_with_defaults(&id).await {
                tracing::warn!("queueing the requested install of {id}: {e:#}");
                self.tell_install_ended(&id, false);
            }
        }
    }

    /// Tell `id`'s store how its install ended, without holding up the queue.
    pub(crate) fn tell_install_ended(&self, id: &GameId, installed: bool) {
        let Some(store) = self.store(&id.runner) else {
            return;
        };
        let id = id.clone();
        self.spawn(async move {
            if let Err(e) = store.install_ended(&id.app_name, installed).await {
                tracing::warn!("reporting the install of {id}: {e:#}");
            }
        });
    }
}
