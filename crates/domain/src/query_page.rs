#[derive(Debug, Clone)]
pub struct QueryPage<T> {
    pub total: u64,
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultPublication {
    Unconfirmed,
    Confirmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultOrigin {
    pub storage_generation: String,
    pub record_revision: u64,
    pub publication: ResultPublication,
}
