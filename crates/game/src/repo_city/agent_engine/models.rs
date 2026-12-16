//! Provider-owned model catalogs. Codex pagination follows Ecky df36c9345183;
//! local adaptation retains labels and normalizes ACP session configuration too.
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Effort {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Model {
    pub id: String,
    pub name: String,
    pub efforts: Vec<Effort>,
    pub default_effort: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Catalog {
    pub choices: Vec<Model>,
    pub current: Option<String>,
    pub efforts: Vec<Effort>,
    pub current_effort: Option<String>,
}
impl Catalog {
    pub fn contains(&self, id: &str) -> bool {
        self.choices.iter().any(|model| model.id == id)
    }
    pub fn model(&self, id: Option<&str>) -> Option<&Model> {
        let id = id.or(self.current.as_deref())?;
        self.choices.iter().find(|model| model.id == id)
    }
    pub fn available_efforts_for(&self, model_id: Option<&str>) -> &[Effort] {
        if let Some(model) = self.model(model_id)
            && !model.efforts.is_empty()
        {
            return &model.efforts;
        }
        &self.efforts
    }
    pub fn available_efforts(&self) -> &[Effort] {
        self.available_efforts_for(None)
    }
    pub fn supports_effort_for(&self, model_id: Option<&str>, effort: &str) -> bool {
        self.available_efforts_for(model_id)
            .iter()
            .any(|choice| choice.id == effort)
    }
    pub fn supports_effort(&self, effort: &str) -> bool {
        self.supports_effort_for(None, effort)
    }
    pub fn default_effort_for(&self, model_id: Option<&str>) -> Option<&str> {
        self.model(model_id)
            .and_then(|model| model.default_effort.as_deref())
    }
    pub fn resolved_effort(&self) -> Option<&str> {
        if let Some(current) = self.current_effort.as_deref()
            && self.supports_effort(current)
        {
            return Some(current);
        }
        self.default_effort_for(None)
            .filter(|effort| self.supports_effort(effort))
    }
    fn normalized(mut self) -> Self {
        let mut seen = HashSet::new();
        self.choices
            .retain(|model| !model.id.trim().is_empty() && seen.insert(model.id.clone()));
        let mut seen_efforts = HashSet::new();
        self.efforts.retain(|effort| {
            !effort.id.trim().is_empty() && seen_efforts.insert(effort.id.clone())
        });
        self
    }
}

fn effort_label(id: &str) -> String {
    match id {
        "xhigh" => "XHigh".into(),
        "xlow" => "XLow".into(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexEffort {
    reasoning_effort: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexModel {
    model: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    is_default: bool,
    #[serde(default)]
    supported_reasoning_efforts: Vec<CodexEffort>,
    #[serde(default)]
    default_reasoning_effort: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexPage {
    data: Vec<CodexModel>,
    next_cursor: Option<String>,
}
pub(super) fn codex_page(value: Value) -> Result<(Catalog, Option<String>), String> {
    let page: CodexPage =
        serde_json::from_value(value).map_err(|e| format!("Invalid provider model list: {e}"))?;
    let mut catalog = Catalog::default();
    for model in page.data.into_iter().filter(|model| !model.hidden) {
        let mut seen_efforts = HashSet::new();
        let efforts: Vec<Effort> = model
            .supported_reasoning_efforts
            .into_iter()
            .filter_map(|entry| {
                let id = entry.reasoning_effort.trim().to_owned();
                (!id.is_empty() && seen_efforts.insert(id.clone())).then(|| Effort {
                    name: effort_label(&id),
                    id,
                })
            })
            .collect();
        let default_effort = model
            .default_reasoning_effort
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty() && efforts.iter().any(|entry| entry.id == *id));
        if model.is_default {
            catalog.current = Some(model.model.clone());
            catalog.current_effort.clone_from(&default_effort);
        }
        catalog.choices.push(Model {
            name: if model.display_name.is_empty() {
                model.model.clone()
            } else {
                model.display_name
            },
            id: model.model,
            efforts,
            default_effort,
        });
    }
    Ok((
        catalog.normalized(),
        page.next_cursor.filter(|cursor| !cursor.is_empty()),
    ))
}

#[derive(Clone, Debug)]
pub(super) struct AcpCatalog {
    pub catalog: Catalog,
    pub config_id: Option<String>,
    pub effort_config_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AcpModels {
    current_model_id: String,
    available_models: Vec<AcpModel>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AcpModel {
    model_id: String,
    name: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    current_value: String,
    options: Vec<ConfigOption>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum ConfigOption {
    Group { options: Vec<ConfigOption> },
    Choice { value: String, name: String },
}
fn options(items: Vec<ConfigOption>, result: &mut Vec<Model>) {
    for item in items {
        match item {
            ConfigOption::Group { options: group } => options(group, result),
            ConfigOption::Choice { value, name } => result.push(Model {
                id: value,
                name,
                efforts: Vec::new(),
                default_effort: None,
            }),
        }
    }
}
fn effort_options(items: Vec<ConfigOption>, result: &mut Vec<Effort>) {
    for item in items {
        match item {
            ConfigOption::Group { options: group } => effort_options(group, result),
            ConfigOption::Choice { value, name } => result.push(Effort {
                name: if name.trim().is_empty() {
                    effort_label(&value)
                } else {
                    name
                },
                id: value,
            }),
        }
    }
}
fn parse_acp_effort(
    configs: &[Value],
) -> Result<Option<(String, Vec<Effort>, Option<String>)>, String> {
    let Some(config) = configs.iter().find(|c| {
        matches!(
            c["category"].as_str(),
            Some("thought_level" | "reasoning_effort")
        ) || matches!(
            c["id"].as_str(),
            Some("thought_level" | "reasoning_effort" | "effort")
        )
    }) else {
        return Ok(None);
    };
    let config: Config = serde_json::from_value(config.clone())
        .map_err(|e| format!("Invalid provider effort configuration: {e}"))?;
    if config.kind != "select" {
        return Ok(None);
    }
    let mut choices = Vec::new();
    effort_options(config.options, &mut choices);
    let current = (!config.current_value.is_empty()).then_some(config.current_value);
    Ok(Some((config.id, choices, current)))
}
pub(super) fn acp(value: &Value) -> Result<Option<AcpCatalog>, String> {
    let mut effort_config_id = None;
    let mut efforts = Vec::new();
    let mut current_effort = None;
    if let Some(configs) = value.get("configOptions") {
        let configs = configs
            .as_array()
            .ok_or("Invalid provider model configuration: expected an array.")?;
        if let Some((id, parsed_efforts, current)) = parse_acp_effort(configs)? {
            effort_config_id = Some(id);
            efforts = parsed_efforts;
            current_effort = current;
        }
        if let Some(config) = configs
            .iter()
            .find(|c| c["category"] == "model" || c["id"] == "model")
        {
            let config: Config = serde_json::from_value(config.clone())
                .map_err(|e| format!("Invalid provider model configuration: {e}"))?;
            if config.kind != "select" {
                return Err("Provider model configuration is not selectable.".into());
            }
            let mut choices = Vec::new();
            options(config.options, &mut choices);
            return Ok(Some(AcpCatalog {
                catalog: Catalog {
                    choices,
                    current: (!config.current_value.is_empty()).then_some(config.current_value),
                    efforts,
                    current_effort,
                }
                .normalized(),
                config_id: Some(config.id),
                effort_config_id,
            }));
        }
    }
    if let Some(models) = value.get("models") {
        let models: AcpModels = serde_json::from_value(models.clone())
            .map_err(|e| format!("Invalid ACP model list: {e}"))?;
        return Ok(Some(AcpCatalog {
            catalog: Catalog {
                current: Some(models.current_model_id),
                choices: models
                    .available_models
                    .into_iter()
                    .map(|m| Model {
                        id: m.model_id,
                        name: m.name,
                        efforts: Vec::new(),
                        default_effort: None,
                    })
                    .collect(),
                efforts,
                current_effort,
            }
            .normalized(),
            config_id: None,
            effort_config_id,
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn catalogs_keep_provider_ids_labels_and_reject_broken_contracts() {
        let (page, next) = codex_page(json!({"data":[{"model":"a","displayName":"A","isDefault":true,"supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"xhigh"},{"reasoningEffort":"low"}],"defaultReasoningEffort":"xhigh"},{"model":"hidden","hidden":true},{"model":"a"}],"nextCursor":"page2"})).unwrap();
        assert_eq!(
            page.choices,
            vec![Model {
                id: "a".into(),
                name: "A".into(),
                efforts: vec![
                    Effort {
                        id: "low".into(),
                        name: "Low".into(),
                    },
                    Effort {
                        id: "xhigh".into(),
                        name: "XHigh".into(),
                    },
                ],
                default_effort: Some("xhigh".into()),
            }]
        );
        assert_eq!(page.current.as_deref(), Some("a"));
        assert_eq!(page.current_effort.as_deref(), Some("xhigh"));
        assert!(page.supports_effort("low"));
        assert!(!page.supports_effort("ultra"));
        assert_eq!(next.as_deref(), Some("page2"));
        assert!(codex_page(json!({})).is_err());
        assert!(acp(&json!({"models":{"currentModelId":"x"}})).is_err());
    }
    #[test]
    fn acp_prefers_model_configuration_and_flattens_grouped_choices() {
        let catalog = acp(&json!({"configOptions":[
            {"id":"other","category":"model","type":"select","currentValue":"b","options":[{"name":"Group","options":[{"value":"a","name":"A"},{"value":"b","name":"B"}]}]},
            {"id":"reasoning","category":"thought_level","type":"select","currentValue":"high","options":[{"value":"low","name":"Low"},{"value":"high","name":"High"}]}
        ],"models":{"currentModelId":"old","availableModels":[]}})).unwrap().unwrap();
        assert_eq!(catalog.config_id.as_deref(), Some("other"));
        assert_eq!(catalog.effort_config_id.as_deref(), Some("reasoning"));
        assert_eq!(catalog.catalog.current.as_deref(), Some("b"));
        assert_eq!(catalog.catalog.current_effort.as_deref(), Some("high"));
        assert!(catalog.catalog.contains("a") && catalog.catalog.contains("b"));
        assert!(catalog.catalog.supports_effort("low") && catalog.catalog.supports_effort("high"));
        assert!(acp(&json!({})).unwrap().is_none());
    }
    #[test]
    fn unrelated_configuration_does_not_break_the_model_contract() {
        let value = json!({"configOptions":[
            {"id":"enabled","type":"boolean","currentValue":true},
            {"id":"model","category":"model","type":"select","currentValue":"chosen","options":[{"value":"chosen","name":"Chosen"}]}
        ]});
        assert_eq!(
            acp(&value).unwrap().unwrap().catalog.current.as_deref(),
            Some("chosen")
        );
    }
}
