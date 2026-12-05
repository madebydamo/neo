use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct ServicesAtRev {
    pub rev: String,
    pub enabled: Vec<String>,
    pub disabled: Vec<String>,
}
