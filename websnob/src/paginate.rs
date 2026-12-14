use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct Pagination {
    pub page: i64,
    pub total_pages: i64,
    pub per_page: i64,
}

impl Pagination {
    pub fn new(requested_page: i64, total: i64, per_page: i64) -> Self {
        let total_pages = (total + per_page - 1) / per_page;
        let page = requested_page.max(1).min(total_pages.max(1));
        Self {
            page,
            total_pages,
            per_page,
        }
    }

    pub fn offset(&self) -> i64 {
        (self.page - 1) * self.per_page
    }
}

/// The query string without `page`, ending in `&` when anything is left, so a page link is `?{query}page=N`.
pub fn query_without_page(query: Option<&str>) -> String {
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or("").as_bytes())
        .filter(|(key, _)| key != "page")
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    if pairs.is_empty() {
        return String::new();
    }
    let mut serializer = form_urlencoded::Serializer::new(String::new());
    serializer.extend_pairs(pairs);
    format!("{}&", serializer.finish())
}

#[cfg(test)]
mod tests {
    use super::query_without_page;

    #[test]
    fn query_without_page_keeps_the_other_parameters() {
        assert_eq!(
            query_without_page(Some("search=a%20b&page=3&sort=name")),
            "search=a+b&sort=name&"
        );
    }

    #[test]
    fn query_without_page_is_empty_without_other_parameters() {
        assert_eq!(query_without_page(None), "");
        assert_eq!(query_without_page(Some("page=2")), "");
    }
}
