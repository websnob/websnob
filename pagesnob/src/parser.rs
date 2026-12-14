use crate::types::*;

pub struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
    html: Html,
    form_index_stack: Vec<usize>,
    active_link_index: Option<usize>,
    active_button_index: Option<usize>,
    active_textarea_index: Option<usize>,
    active_select_index: Option<usize>,
    active_option: Option<(usize, usize)>,
}

impl<'a> Parser<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            html: Html::default(),
            form_index_stack: Vec::new(),
            active_link_index: None,
            active_button_index: None,
            active_textarea_index: None,
            active_select_index: None,
            active_option: None,
        }
    }

    pub fn parse(mut self) -> Html {
        while self.pos < self.data.len() {
            let start = self.pos;

            // Scan for next '<'
            while self.pos < self.data.len() && self.data[self.pos] != b'<' {
                self.pos += 1;
            }

            // Everything before '<' is text
            if self.pos > start {
                self.append_text(start, self.pos);
            }
            if self.pos >= self.data.len() {
                break;
            }

            // We're at '<'
            let after_lt = self.pos + 1;
            if after_lt >= self.data.len() {
                self.append_text(self.pos, self.pos + 1);
                self.pos += 1;
                break;
            }

            let next = self.data[after_lt];
            if next == b'!' && self.starts_with_at(after_lt, b"!--") {
                self.pos = after_lt + 3;
                self.skip_to_comment_end();
            } else if next == b'/' {
                self.pos = after_lt + 1;
                self.handle_close_tag();
            } else if next.is_ascii_alphabetic() {
                self.pos = after_lt;
                self.handle_open_tag();
            } else {
                // Not a real tag — treat '<' as text
                self.append_text(self.pos, self.pos + 1);
                self.pos += 1;
            }
        }

        self.post_process();
        self.html
    }

    // ── Text accumulation ──────────────────────────────────────────

    fn append_text(&mut self, start: usize, end: usize) {
        let text = String::from_utf8_lossy(&self.data[start..end]);

        self.html.plain_text.push_str(&text);

        if let Some(idx) = self.active_link_index {
            self.html.links[idx]
                .inner_text
                .get_or_insert_with(String::new)
                .push_str(&text);
        }
        if let Some(idx) = self.active_button_index {
            self.html.buttons[idx]
                .inner_text
                .get_or_insert_with(String::new)
                .push_str(&text);
        }
        if let Some(idx) = self.active_textarea_index {
            self.html.inputs[idx]
                .value
                .as_mut()
                .unwrap()
                .push_str(&text);
        }
        if let Some((sel_idx, opt_idx)) = self.active_option {
            self.html.selects[sel_idx].options[opt_idx]
                .inner_text
                .get_or_insert_with(String::new)
                .push_str(&text);
        }
    }

    // ── Comment skipping ───────────────────────────────────────────

    fn skip_to_comment_end(&mut self) {
        while self.pos + 2 < self.data.len() {
            if self.data[self.pos] == b'-'
                && self.data[self.pos + 1] == b'-'
                && self.data[self.pos + 2] == b'>'
            {
                self.pos += 3;
                return;
            }
            self.pos += 1;
        }
        self.pos = self.data.len();
    }

    // ── Open tag handling ──────────────────────────────────────────

    fn handle_open_tag(&mut self) {
        let tag_name = self.read_tag_name();

        if eq_ignore_case(&tag_name, b"a") {
            let attrs = self.parse_attrs(&[b"href", b"id", b"class"]);
            self.html.links.push(Link {
                href: attrs[0].clone(),
                id: attrs[1].clone(),
                class: attrs[2].clone(),
                inner_text: None,
            });
            self.active_link_index = Some(self.html.links.len() - 1);
        } else if eq_ignore_case(&tag_name, b"form") {
            let attrs = self.parse_attrs(&[b"id", b"action", b"method", b"data-method"]);
            let form = Form {
                id: attrs[0].clone(),
                url: attrs[1].clone(),
                http_method: attrs[2].clone(),
                data_method: attrs[3].clone(),
            };
            self.html.forms.push(form);
            self.form_index_stack.push(self.html.forms.len() - 1);
        } else if eq_ignore_case(&tag_name, b"input") {
            let attrs = self.parse_attrs(&[
                b"id",
                b"class",
                b"name",
                b"value",
                b"type",
                b"checked",
                b"data-type",
                b"disabled",
                b"data-file-text",
                b"data-max-bytes",
            ]);
            let input_type = attrs[4].clone();
            let checked = attrs[5].is_some();
            let disabled = attrs[7].is_some();
            let value = if input_type.as_deref() == Some("checkbox") && attrs[3].is_none() {
                Some("on".to_string())
            } else {
                attrs[3].clone()
            };
            self.html.inputs.push(Input {
                id: attrs[0].clone(),
                class: attrs[1].clone(),
                name: attrs[2].clone(),
                value,
                form_index: self.form_index_stack.last().copied(),
                input_type,
                data_type: attrs[6].clone(),
                checked,
                disabled,
                file_text: attrs[8].is_some(),
                max_bytes: attrs[9].as_deref().and_then(|b| b.parse().ok()),
            });
        } else if eq_ignore_case(&tag_name, b"button") {
            let attrs = self.parse_attrs(&[b"id", b"class", b"name", b"value"]);
            self.html.buttons.push(Button {
                id: attrs[0].clone(),
                class: attrs[1].clone(),
                form_index: self.form_index_stack.last().copied(),
                inner_text: None,
                name: attrs[2].clone(),
                value: attrs[3].clone(),
            });
            self.active_button_index = Some(self.html.buttons.len() - 1);
        } else if eq_ignore_case(&tag_name, b"select") {
            let attrs = self.parse_attrs(&[b"id", b"class", b"name", b"data-type"]);
            self.html.selects.push(Select {
                id: attrs[0].clone(),
                class: attrs[1].clone(),
                name: attrs[2].clone(),
                data_type: attrs[3].clone(),
                form_index: self.form_index_stack.last().copied(),
                options: Vec::new(),
            });
            self.active_select_index = Some(self.html.selects.len() - 1);
        } else if eq_ignore_case(&tag_name, b"option") {
            if let Some(sel_idx) = self.active_select_index {
                let attrs = self.parse_attrs(&[b"value", b"selected"]);
                let selected = attrs[1].is_some();
                self.html.selects[sel_idx].options.push(SelectOption {
                    value: attrs[0].clone(),
                    inner_text: None,
                    selected,
                });
                let opt_idx = self.html.selects[sel_idx].options.len() - 1;
                self.active_option = Some((sel_idx, opt_idx));
            } else {
                self.skip_to_tag_end();
            }
        } else if eq_ignore_case(&tag_name, b"textarea") {
            let attrs = self.parse_attrs(&[b"id", b"class", b"name", b"disabled"]);
            self.html.inputs.push(Input {
                id: attrs[0].clone(),
                class: attrs[1].clone(),
                name: attrs[2].clone(),
                value: Some(String::new()),
                form_index: self.form_index_stack.last().copied(),
                input_type: None,
                data_type: None,
                checked: false,
                disabled: attrs[3].is_some(),
                file_text: false,
                max_bytes: None,
            });
            self.active_textarea_index = Some(self.html.inputs.len() - 1);
        } else if eq_ignore_case(&tag_name, b"script") {
            self.skip_to_tag_end();
            self.skip_raw_content(b"</script>");
        } else if eq_ignore_case(&tag_name, b"style") {
            self.skip_to_tag_end();
            self.skip_raw_content(b"</style>");
        } else if eq_ignore_case(&tag_name, b"noscript") {
            self.skip_to_tag_end();
            self.skip_raw_content(b"</noscript>");
        } else if eq_ignore_case(&tag_name, b"template") {
            self.skip_to_tag_end();
            self.skip_raw_content(b"</template>");
        } else {
            self.skip_to_tag_end();
        }
    }

    // ── Close tag handling ─────────────────────────────────────────

    fn handle_close_tag(&mut self) {
        let tag_name = self.read_tag_name();

        if eq_ignore_case(&tag_name, b"a") {
            self.active_link_index = None;
        } else if eq_ignore_case(&tag_name, b"form") {
            self.form_index_stack.pop();
        } else if eq_ignore_case(&tag_name, b"button") {
            self.active_button_index = None;
        } else if eq_ignore_case(&tag_name, b"textarea") {
            self.active_textarea_index = None;
        } else if eq_ignore_case(&tag_name, b"option") {
            if let Some((sel_idx, opt_idx)) = self.active_option {
                let opt = &mut self.html.selects[sel_idx].options[opt_idx];
                if opt.value.is_none() {
                    opt.value = opt.inner_text.clone();
                }
            }
            self.active_option = None;
        } else if eq_ignore_case(&tag_name, b"select") {
            if let Some(sel_idx) = self.active_select_index {
                let select = &mut self.html.selects[sel_idx];
                if !select.options.iter().any(|o| o.selected) {
                    if let Some(first) = select.options.first_mut() {
                        first.selected = true;
                    }
                }
            }
            self.active_select_index = None;
            self.active_option = None;
        }

        // Skip past '>'
        while self.pos < self.data.len() && self.data[self.pos] != b'>' {
            self.pos += 1;
        }
        if self.pos < self.data.len() {
            self.pos += 1;
        }
    }

    // ── Tag name reading ───────────────────────────────────────────

    /// Read a tag name starting at the current position.
    /// Advances past the name, stopping at whitespace, '>', or '/'.
    fn read_tag_name(&mut self) -> &'a [u8] {
        let start = self.pos;
        while self.pos < self.data.len() {
            let ch = self.data[self.pos];
            if ch.is_ascii_whitespace() || ch == b'>' || ch == b'/' {
                break;
            }
            self.pos += 1;
        }
        &self.data[start..self.pos]
    }

    // ── Attribute parsing ──────────────────────────────────────────

    /// Parse attributes from the current position (just after tag name) until '>'.
    /// Returns values for each requested attribute name, in order.
    fn parse_attrs(&mut self, wanted: &[&[u8]]) -> Vec<Option<String>> {
        let mut results: Vec<Option<String>> = vec![None; wanted.len()];

        loop {
            self.skip_ws();

            if self.pos >= self.data.len() {
                break;
            }

            let ch = self.data[self.pos];
            if ch == b'>' {
                self.pos += 1;
                break;
            }
            if ch == b'/' {
                self.pos += 1;
                continue;
            }

            // Read attribute name
            let attr_start = self.pos;
            while self.pos < self.data.len() {
                let c = self.data[self.pos];
                if c == b'=' || c.is_ascii_whitespace() || c == b'>' || c == b'/' {
                    break;
                }
                self.pos += 1;
            }
            let attr_name = &self.data[attr_start..self.pos];

            if attr_name.is_empty() {
                self.pos += 1;
                continue;
            }

            // Check for '=' (attribute has a value)
            self.skip_ws();
            if self.pos < self.data.len() && self.data[self.pos] == b'=' {
                self.pos += 1;
                self.skip_ws();

                let value = self.read_attr_value();

                for (i, w) in wanted.iter().enumerate() {
                    if results[i].is_none() && eq_ignore_case(attr_name, w) {
                        results[i] = Some(value);
                        break;
                    }
                }
            } else {
                // Bare attribute (no value) — store empty string if wanted
                for (i, w) in wanted.iter().enumerate() {
                    if results[i].is_none() && eq_ignore_case(attr_name, w) {
                        results[i] = Some(String::new());
                        break;
                    }
                }
            }
        }

        results
    }

    fn read_attr_value(&mut self) -> String {
        if self.pos >= self.data.len() {
            return String::new();
        }

        let quote = self.data[self.pos];
        if quote == b'"' || quote == b'\'' {
            self.pos += 1;
            let start = self.pos;
            while self.pos < self.data.len() && self.data[self.pos] != quote {
                self.pos += 1;
            }
            let val = String::from_utf8_lossy(&self.data[start..self.pos]).into_owned();
            if self.pos < self.data.len() {
                self.pos += 1;
            }
            val
        } else {
            // Unquoted value — read until whitespace or '>'
            let start = self.pos;
            while self.pos < self.data.len()
                && !self.data[self.pos].is_ascii_whitespace()
                && self.data[self.pos] != b'>'
            {
                self.pos += 1;
            }
            String::from_utf8_lossy(&self.data[start..self.pos]).into_owned()
        }
    }

    // ── Skipping helpers ───────────────────────────────────────────

    fn skip_ws(&mut self) {
        while self.pos < self.data.len() && self.data[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    /// Skip to the end of an opening tag ('>' character), respecting quoted attribute values.
    fn skip_to_tag_end(&mut self) {
        while self.pos < self.data.len() {
            let ch = self.data[self.pos];
            if ch == b'"' || ch == b'\'' {
                self.pos += 1;
                while self.pos < self.data.len() && self.data[self.pos] != ch {
                    self.pos += 1;
                }
                if self.pos < self.data.len() {
                    self.pos += 1;
                }
            } else if ch == b'>' {
                self.pos += 1;
                return;
            } else {
                self.pos += 1;
            }
        }
    }

    /// Skip raw content (e.g. inside script/style) until the closing tag sequence.
    fn skip_raw_content(&mut self, close_tag: &[u8]) {
        while self.pos + close_tag.len() <= self.data.len() {
            if eq_ignore_case(&self.data[self.pos..self.pos + close_tag.len()], close_tag) {
                self.pos += close_tag.len();
                return;
            }
            self.pos += 1;
        }
        self.pos = self.data.len();
    }

    fn starts_with_at(&self, pos: usize, needle: &[u8]) -> bool {
        pos + needle.len() <= self.data.len() && self.data[pos..pos + needle.len()] == *needle
    }

    // ── Post-processing ────────────────────────────────────────────

    fn post_process(&mut self) {
        self.html.plain_text = collapse_whitespace(&self.html.plain_text);

        for link in &mut self.html.links {
            if let Some(ref mut text) = link.inner_text {
                *text = collapse_whitespace(text);
            }
        }
        for button in &mut self.html.buttons {
            if let Some(ref mut text) = button.inner_text {
                *text = collapse_whitespace(text);
            }
        }
        for select in &mut self.html.selects {
            for opt in &mut select.options {
                if let Some(ref mut text) = opt.inner_text {
                    *text = collapse_whitespace(text);
                }
            }
        }
    }
}

// ── Helpers ────────────────────────────────────────────────────────

fn eq_ignore_case(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i].to_ascii_lowercase() != b[i].to_ascii_lowercase() {
            return false;
        }
        i += 1;
    }
    true
}

/// Collapse runs of whitespace into single spaces and trim leading/trailing.
fn collapse_whitespace(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut last_was_ws = true; // starts true to trim leading whitespace
    for ch in s.chars() {
        if ch.is_ascii_whitespace() {
            if !last_was_ws {
                result.push(' ');
                last_was_ws = true;
            }
        } else {
            result.push(ch);
            last_was_ws = false;
        }
    }
    if result.ends_with(' ') {
        result.pop();
    }
    result
}

#[cfg(test)]
mod tests {
    use crate::parse;

    #[test]
    fn basic_link_extraction() {
        let html = r#"<a href="/about" id="lnk" class="nav">About Us</a>"#;
        let page = parse(html);
        assert_eq!(page.links.len(), 1);
        let link = &page.links[0];
        assert_eq!(link.href.as_deref(), Some("/about"));
        assert_eq!(link.id.as_deref(), Some("lnk"));
        assert_eq!(link.class.as_deref(), Some("nav"));
        assert_eq!(link.inner_text.as_deref(), Some("About Us"));
    }

    #[test]
    fn basic_form_extraction() {
        let html = r#"<form id="login" action="/login" method="POST">
            <input name="user" value="admin" id="u" class="inp" />
            <button id="btn" class="primary">Sign In</button>
        </form>"#;
        let page = parse(html);
        assert_eq!(page.forms.len(), 1);
        assert_eq!(page.forms[0].id.as_deref(), Some("login"));
        assert_eq!(page.forms[0].url.as_deref(), Some("/login"));
        assert_eq!(page.forms[0].http_method.as_deref(), Some("POST"));

        assert_eq!(page.inputs.len(), 1);
        assert_eq!(page.inputs[0].name.as_deref(), Some("user"));
        assert_eq!(page.inputs[0].value.as_deref(), Some("admin"));
        assert_eq!(page.inputs[0].form_index, Some(0));

        assert_eq!(page.buttons.len(), 1);
        assert_eq!(page.buttons[0].form_index, Some(0));
        assert_eq!(page.buttons[0].inner_text.as_deref(), Some("Sign In"));
    }

    #[test]
    fn form_nesting_and_explicit_form_attr() {
        let html = r#"
        <form id="outer">
            <input name="inside" />
            <form id="inner">
                <input name="nested" />
            </form>
        </form>
        <input name="orphan" />
        "#;
        let page = parse(html);
        let inside = page
            .inputs
            .iter()
            .find(|i| i.name.as_deref() == Some("inside"))
            .unwrap();
        assert_eq!(inside.form_index, Some(0)); // outer
        let nested = page
            .inputs
            .iter()
            .find(|i| i.name.as_deref() == Some("nested"))
            .unwrap();
        assert_eq!(nested.form_index, Some(1)); // inner
        let orphan = page
            .inputs
            .iter()
            .find(|i| i.name.as_deref() == Some("orphan"))
            .unwrap();
        assert!(orphan.form_index.is_none());
    }

    #[test]
    fn script_and_style_excluded_from_text() {
        let html = r#"<p>Hello</p>
        <script>var x = "<a href='trap'>not a link</a>";</script>
        <style>.foo { color: red; }</style>
        <p>World</p>"#;
        let page = parse(html);
        assert!(page.plain_text.contains("Hello"));
        assert!(page.plain_text.contains("World"));
        assert!(!page.plain_text.contains("var x"));
        assert!(!page.plain_text.contains(".foo"));
        assert_eq!(page.links.len(), 0);
    }

    #[test]
    fn quoted_attributes_with_special_chars() {
        let html = r#"<a href="/path?a=1&b=2" id="link-with->-in-id">text</a>"#;
        let page = parse(html);
        assert_eq!(page.links.len(), 1);
        assert_eq!(page.links[0].href.as_deref(), Some("/path?a=1&b=2"));
        assert_eq!(page.links[0].id.as_deref(), Some("link-with->-in-id"));
    }

    #[test]
    fn plain_text_whitespace_collapse() {
        let html = "  <p>  Hello   World  </p>  <div>  Foo  </div>  ";
        let page = parse(html);
        assert_eq!(page.plain_text, "Hello World Foo");
    }

    #[test]
    fn html_comments_are_skipped() {
        let html = "Hello <!-- this is a comment <a href='nope'>bad</a> --> World";
        let page = parse(html);
        assert_eq!(page.links.len(), 0);
        assert!(page.plain_text.contains("Hello"));
        assert!(page.plain_text.contains("World"));
        assert!(!page.plain_text.contains("comment"));
    }

    #[test]
    fn case_insensitive_tags() {
        let html = r#"<A HREF="/upper">Upper</A><FORM ID="f" ACTION="/a" METHOD="get"></FORM>"#;
        let page = parse(html);
        assert_eq!(page.links.len(), 1);
        assert_eq!(page.links[0].href.as_deref(), Some("/upper"));
        assert_eq!(page.forms.len(), 1);
        assert_eq!(page.forms[0].id.as_deref(), Some("f"));
    }

    #[test]
    fn self_closing_input() {
        let html = r#"<input name="email" value="test@example.com" />"#;
        let page = parse(html);
        assert_eq!(page.inputs.len(), 1);
        assert_eq!(page.inputs[0].name.as_deref(), Some("email"));
        assert_eq!(page.inputs[0].value.as_deref(), Some("test@example.com"));
    }

    #[test]
    fn multiple_links() {
        let html = r#"
        <a href="/one">One</a>
        <a href="/two">Two</a>
        <a href="/three">Three</a>
        "#;
        let page = parse(html);
        assert_eq!(page.links.len(), 3);
        assert_eq!(page.links[0].inner_text.as_deref(), Some("One"));
        assert_eq!(page.links[1].inner_text.as_deref(), Some("Two"));
        assert_eq!(page.links[2].inner_text.as_deref(), Some("Three"));
    }

    #[test]
    fn noscript_and_template_excluded() {
        let html = r#"<p>Visible</p>
        <noscript><a href="/no">hidden</a></noscript>
        <template><a href="/tmpl">also hidden</a></template>
        <p>Also visible</p>"#;
        let page = parse(html);
        assert_eq!(page.links.len(), 0);
        assert!(page.plain_text.contains("Visible"));
        assert!(page.plain_text.contains("Also visible"));
        assert!(!page.plain_text.contains("hidden"));
    }

    #[test]
    fn unquoted_attribute_values() {
        let html = r#"<a href=/about id=lnk class=nav>Link</a>"#;
        let page = parse(html);
        assert_eq!(page.links.len(), 1);
        assert_eq!(page.links[0].href.as_deref(), Some("/about"));
        assert_eq!(page.links[0].id.as_deref(), Some("lnk"));
        assert_eq!(page.links[0].class.as_deref(), Some("nav"));
    }

    #[test]
    fn empty_html() {
        let page = parse("");
        assert_eq!(page.links.len(), 0);
        assert_eq!(page.forms.len(), 0);
        assert_eq!(page.inputs.len(), 0);
        assert_eq!(page.buttons.len(), 0);
        assert_eq!(page.plain_text, "");
    }

    #[test]
    fn select_basic() {
        let html = r#"
            <form id="f">
                <select name="color">
                    <option value="r">Red</option>
                    <option value="g">Green</option>
                    <option value="b">Blue</option>
                </select>
            </form>"#;
        let page = parse(html);
        assert_eq!(page.selects.len(), 1);
        let sel = &page.selects[0];
        assert_eq!(sel.name.as_deref(), Some("color"));
        assert_eq!(sel.form_index, Some(0));
        assert_eq!(sel.options.len(), 3);
        // First option selected by default
        assert!(sel.options[0].selected);
        assert!(!sel.options[1].selected);
        assert_eq!(sel.options[0].value.as_deref(), Some("r"));
        assert_eq!(sel.options[0].inner_text.as_deref(), Some("Red"));
    }

    #[test]
    fn select_with_selected_attr() {
        let html = r#"
            <select name="size">
                <option value="s">Small</option>
                <option value="m" selected>Medium</option>
                <option value="l">Large</option>
            </select>"#;
        let page = parse(html);
        assert!(!page.selects[0].options[0].selected);
        assert!(page.selects[0].options[1].selected);
        assert!(!page.selects[0].options[2].selected);
    }

    #[test]
    fn select_option_value_fallback() {
        let html = r#"<select name="x"><option>Red</option></select>"#;
        let page = parse(html);
        // No value attr → falls back to inner text
        assert_eq!(page.selects[0].options[0].value.as_deref(), Some("Red"));
    }

    #[test]
    fn select_in_form_submission() {
        let html = r#"
            <form action="/go" method="POST">
                <input name="name" value="Alice" />
                <select name="role">
                    <option value="admin">Admin</option>
                    <option value="user" selected>User</option>
                </select>
                <button>Submit</button>
            </form>"#;
        let page = parse(html);
        let req = page.click_button("Submit");
        let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
        assert_eq!(body["name"], "Alice");
        assert_eq!(body["role"], "user");
    }

    #[test]
    fn textarea_with_content() {
        let html = r#"<form id="f"><textarea name="bio">Hello World</textarea></form>"#;
        let page = parse(html);
        assert_eq!(page.inputs.len(), 1);
        assert_eq!(page.inputs[0].name.as_deref(), Some("bio"));
        assert_eq!(page.inputs[0].value.as_deref(), Some("Hello World"));
        assert_eq!(page.inputs[0].form_index, Some(0));
    }

    #[test]
    fn textarea_empty() {
        let page = parse(r#"<textarea name="bio"></textarea>"#);
        assert_eq!(page.inputs.len(), 1);
        assert_eq!(page.inputs[0].value.as_deref(), Some(""));
    }

    #[test]
    fn textarea_multiline() {
        let page = parse("<textarea name=\"bio\">line1\nline2</textarea>");
        assert_eq!(page.inputs[0].value.as_deref(), Some("line1\nline2"));
    }

    #[test]
    fn textarea_fill_and_submit() {
        let html = r#"<form action="/go" method="POST"><textarea name="bio">old</textarea><button>Save</button></form>"#;
        let mut page = parse(html);
        page.fill_input("bio", "new text");
        let req = page.click_button("Save");
        let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
        assert_eq!(body["bio"], "new text");
    }

    #[test]
    fn button_outside_form() {
        let html = r#"<button id="standalone" class="btn">Click Me</button>"#;
        let page = parse(html);
        assert_eq!(page.buttons.len(), 1);
        assert!(page.buttons[0].form_index.is_none());
        assert_eq!(page.buttons[0].inner_text.as_deref(), Some("Click Me"));
    }
}
