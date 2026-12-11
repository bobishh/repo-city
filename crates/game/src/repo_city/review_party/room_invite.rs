//! The same invitation is used by the desktop clipboard, browser and QR encoder.
use super::room_protocol::{Scope, endpoint_id};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::{Deserialize, Serialize};

pub(super) const WEB_ORIGIN: &str = "https://repo-city.meta-uber-engineer.dev";
const INVALID_INVITATION: &str = "Paste a complete Repo City room invitation.";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Invitation {
    pub version: u8,
    pub scope: Scope,
    pub endpoint: String,
    pub relay: String,
    pub key: String,
    pub invite: String,
}

impl Invitation {
    pub(super) fn from_link(link: &str) -> Result<Self, &'static str> {
        let (_, fragment) = link.trim().split_once("#room=").ok_or(INVALID_INVITATION)?;
        if fragment.len() > 1024 {
            return Err(INVALID_INVITATION);
        }
        let bytes = URL_SAFE_NO_PAD
            .decode(fragment)
            .map_err(|_| INVALID_INVITATION)?;
        let invitation: Self = serde_json::from_slice(&bytes).map_err(|_| INVALID_INVITATION)?;
        invitation.validate()?;
        Ok(invitation)
    }

    pub(super) fn to_link(&self, origin: &str) -> Result<String, &'static str> {
        self.validate()?;
        let encoded =
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).map_err(|_| INVALID_INVITATION)?);
        Ok(format!("{}/#room={encoded}", origin.trim_end_matches('/')))
    }

    fn validate(&self) -> Result<(), &'static str> {
        let token = |value: &str| value.len() == 43 && URL_SAFE_NO_PAD.decode(value).is_ok();
        if self.version != 1
            || !self.scope.valid()
            || !endpoint_id(&self.endpoint)
            || !token(&self.key)
            || !token(&self.invite)
            || !valid_relay(&self.relay)
        {
            return Err(INVALID_INVITATION);
        }
        Ok(())
    }
}

pub(super) fn valid_relay(url: &str) -> bool {
    let authority = url.strip_prefix("https://").or_else(|| {
        let value = url.strip_prefix("http://")?;
        value.starts_with("127.0.0.1:").then_some(value)
    });
    authority.is_some_and(|authority| {
        let authority = authority.trim_end_matches('/');
        !authority.is_empty()
            && authority.len() <= 150
            && authority
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b':'))
    })
}

pub(super) fn qr_cells(link: &str) -> Result<(usize, Vec<u8>), &'static str> {
    let qr = QrCode::encode_text(link, QrCodeEcc::Medium)
        .map_err(|_| "Invitation is too long for a QR code.")?;
    const QUIET_ZONE: i32 = 4;
    let width = qr.size() + QUIET_ZONE * 2;
    let cells = (0..width)
        .flat_map(|y| (0..width).map(move |x| (x - QUIET_ZONE, y - QUIET_ZONE)))
        .map(|(x, y)| if qr.get_module(x, y) { 0 } else { 255 })
        .collect();
    Ok((width as usize, cells))
}
