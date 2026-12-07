#[derive(Debug, Clone)]
pub struct QueryPage<T> {
    pub total: u64,
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}
