//! Browser host exposes the same authority and framing used by macOS.
#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
mod room_authority;
#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
mod room_invite;
#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
mod room_protocol;
#[cfg(target_arch = "wasm32")]
mod room_rpc;
#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
mod room_state;

fn main() {}

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::{
        room_invite::{Invitation, qr_cells},
        room_rpc::Gateway,
        room_state::RoomError,
    };
    use serde_json::Value;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    pub struct RoomHost {
        gateway: Gateway,
        admission: String,
    }

    #[wasm_bindgen]
    impl RoomHost {
        #[wasm_bindgen(constructor)]
        pub fn new(endpoint: &str, comparison: &str, now: f64) -> Result<Self, JsError> {
            let comparison: Value = serde_json::from_str(comparison)
                .map_err(|error| JsError::new(&error.to_string()))?;
            let (gateway, admission) = Gateway::host(endpoint, comparison, now as u64)
                .map_err(|error: RoomError| JsError::new(&format!("{error:?}")))?;
            Ok(Self {
                gateway,
                admission: admission.to_string(),
            })
        }

        pub fn admission(&self) -> String {
            self.admission.clone()
        }

        pub fn exchange(&mut self, endpoint: &str, request: &[u8], now: f64) -> Vec<u8> {
            self.gateway.exchange(endpoint, request, now as u64)
        }
    }

    #[wasm_bindgen(js_name = invitationQr)]
    pub fn invitation_qr(link: &str) -> Result<Vec<u8>, JsError> {
        let (width, cells) = qr_cells(link).map_err(JsError::new)?;
        let mut bytes = vec![width as u8];
        bytes.extend(cells);
        Ok(bytes)
    }

    #[wasm_bindgen(js_name = parseRoomInvitation)]
    pub fn parse_room_invitation(link: &str) -> Result<String, JsError> {
        let invite = Invitation::from_link(link).map_err(JsError::new)?;
        serde_json::to_string(&invite).map_err(|error| JsError::new(&error.to_string()))
    }

    #[wasm_bindgen(js_name = formatRoomInvitation)]
    pub fn format_room_invitation(value: &str, origin: &str) -> Result<String, JsError> {
        let invite: Invitation =
            serde_json::from_str(value).map_err(|error| JsError::new(&error.to_string()))?;
        invite.to_link(origin).map_err(JsError::new)
    }
}
