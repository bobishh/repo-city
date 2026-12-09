//! Published parser and resolver profiles for the Connections worker.
use serde::Deserialize;

#[cfg(not(target_arch = "wasm32"))]
const BUNDLED: &str = include_str!("../../../../config/connection-grammars.json");
#[cfg(target_os = "macos")]
const URL: &str =
    "https://raw.githubusercontent.com/bobishh/repo-city/main/config/connection-grammars.json";

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Extractor {
    Rust,
    Javascript,
    Query,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Resolver {
    Rust,
    Javascript,
    Relative,
    Include,
    Go,
}

#[derive(Clone, Deserialize)]
pub(super) struct Profile {
    pub name: String,
    #[cfg(not(target_arch = "wasm32"))]
    extensions: Vec<String>,
    #[allow(dead_code)]
    pub extractor: Extractor,
    pub resolver: Resolver,
    #[serde(default)]
    pub suffixes: Vec<String>,
    #[allow(dead_code)]
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub query: String,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
struct Catalog {
    schema: u32,
    profiles: Vec<Profile>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Catalog {
    fn find(&self, extension: &str) -> Option<Profile> {
        (self.schema == 1)
            .then(|| {
                self.profiles.iter().find(|pack| {
                    let available = cfg!(target_os = "macos")
                        || pack.extractor != Extractor::Query
                        || pack.name == "go";
                    available && pack.extensions.iter().any(|key| key == extension)
                })
            })
            .flatten()
            .cloned()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn bundled() -> &'static Catalog {
    static CATALOG: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| serde_json::from_str(BUNDLED).expect("bundled Connections profiles"))
}

#[derive(Default)]
pub(super) struct Profiles {
    #[cfg(target_os = "macos")]
    downloaded: Option<Catalog>,
    #[cfg(target_os = "macos")]
    checked: bool,
}

impl Profiles {
    pub fn find(&mut self, path: &str) -> Result<Option<Profile>, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let extension = super::extension(path).to_ascii_lowercase();
            #[cfg(target_os = "macos")]
            {
                if self.checked {
                    return Ok(bundled().find(&extension).or_else(|| {
                        self.downloaded
                            .as_ref()
                            .and_then(|value| value.find(&extension))
                    }));
                }
                if let Some(profile) = bundled().find(&extension) {
                    return Ok(Some(profile));
                }
                if !cfg!(test) && !extension.is_empty() {
                    self.checked = true;
                    self.downloaded = super::grammars::connection_catalog(URL)
                        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
                    return Ok(self
                        .downloaded
                        .as_ref()
                        .and_then(|value| value.find(&extension)));
                }
            }
            Ok(bundled().find(&extension))
        }
        #[cfg(target_arch = "wasm32")]
        {
            match browser_profile(path).as_str() {
                "" => Err("Loading connection grammar…".into()),
                "null" => Ok(None),
                profile => serde_json::from_str(profile)
                    .map(Some)
                    .map_err(|error| error.to_string()),
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = repoCity, js_name = connectionProfile)]
    fn browser_profile(path: &str) -> String;
}
