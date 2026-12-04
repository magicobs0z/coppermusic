use crate::service::PlayerService;
use player_domain::{AuthPoll, AuthPollStatus, AuthStatus, PlayerResult, ProviderId, QrSession};
use player_source::MusicProvider;

impl PlayerService {
    pub fn auth_status(&self) -> Vec<AuthStatus> {
        self.auth_statuses()
    }

    pub async fn qr_begin(&self, provider: ProviderId) -> PlayerResult<QrSession> {
        self.ensure_enabled(provider)?;
        let provider = self.registry.get(provider)?;
        provider.qr_begin().await
    }

    pub async fn qr_poll(&self, provider: ProviderId, session_id: &str) -> PlayerResult<AuthPoll> {
        self.ensure_enabled(provider)?;
        let entry = self.registry.get(provider)?;
        let result = entry.qr_poll(session_id).await?;
        if result.status != AuthPollStatus::Confirmed {
            return Ok(AuthPoll {
                status: result.status,
                account: result.account,
            });
        }
        if let Some(cookie) = &result.cookie {
            self.secrets.set(provider, cookie)?;
            entry.set_cookie(Some(cookie.clone()));
        }
        let account = match result.account {
            Some(account) => Some(account),
            None => entry.account().await.ok().flatten(),
        };
        if let Some(account) = &account {
            self.store.set_account(provider, account)?;
        }
        self.broadcast_auth();
        Ok(AuthPoll {
            status: AuthPollStatus::Confirmed,
            account,
        })
    }

    pub async fn qr_cancel(&self, provider: ProviderId, session_id: &str) -> PlayerResult<()> {
        self.ensure_enabled(provider)?;
        let entry = self.registry.get(provider)?;
        entry.qr_cancel(session_id).await
    }

    pub async fn logout(&self, provider: ProviderId) -> PlayerResult<()> {
        self.ensure_enabled(provider)?;
        if let Ok(entry) = self.registry.get(provider) {
            entry.set_cookie(None);
        }
        self.secrets.remove(provider)?;
        self.store.remove_account(provider)?;
        self.broadcast_auth();
        Ok(())
    }
}
