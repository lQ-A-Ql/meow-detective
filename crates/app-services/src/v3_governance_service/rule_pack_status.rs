use transport::dto::{RulePackInfoDto, RulePackStatusDto};

pub(crate) fn build_rule_pack_status() -> RulePackStatusDto {
    use crate::rule_pack::V2_STANDARD_TOML;
    #[derive(serde::Deserialize)]
    struct Manifest {
        name: String,
        version: String,
        author: String,
        scope: Vec<String>,
    }
    #[derive(serde::Deserialize)]
    struct Pack {
        manifest: Manifest,
        #[serde(default)]
        rules: Vec<serde::de::IgnoredAny>,
    }
    static STATUS: std::sync::OnceLock<RulePackStatusDto> = std::sync::OnceLock::new();
    STATUS
        .get_or_init(|| {
            let pack = toml::from_str::<Pack>(V2_STANDARD_TOML)
                .expect("built-in rule-pack definition must be valid");
            RulePackStatusDto {
                loaded_packs: vec![RulePackInfoDto {
                    name: pack.manifest.name,
                    version: pack.manifest.version,
                    author: pack.manifest.author,
                    rule_count: pack.rules.len() as u32,
                    scope: pack.manifest.scope,
                }],
                total_rule_count: pack.rules.len() as u32,
                load_status: "loaded".into(),
                execution_status: "not_executed".into(),
            }
        })
        .clone()
}
