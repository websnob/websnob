use http::Request;

#[derive(Debug, Default, Clone)]
pub struct Html {
    pub forms: Vec<Form>,
    pub buttons: Vec<Button>,
    pub links: Vec<Link>,
    pub inputs: Vec<Input>,
    pub selects: Vec<Select>,
    pub plain_text: String,
    pub source: String,
}

#[derive(Debug, Default, Clone)]
pub struct Form {
    pub id: Option<String>,
    pub url: Option<String>,
    pub http_method: Option<String>,
    pub data_method: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub struct Button {
    pub(crate) form_index: Option<usize>,
    pub inner_text: Option<String>,
    pub id: Option<String>,
    pub class: Option<String>,
    pub name: Option<String>,
    pub value: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub struct Link {
    pub href: Option<String>,
    pub inner_text: Option<String>,
    pub id: Option<String>,
    pub class: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub struct Input {
    pub(crate) form_index: Option<usize>,
    pub value: Option<String>,
    pub name: Option<String>,
    pub id: Option<String>,
    pub class: Option<String>,
    pub input_type: Option<String>,
    pub data_type: Option<String>,
    pub checked: bool,
    pub disabled: bool,
    /// `<input type="file" data-file-text>`: posts the chosen file's text, see [`Html::attach_file`].
    pub file_text: bool,
    /// `data-max-bytes`: the largest file a `data-file-text` input accepts.
    pub max_bytes: Option<usize>,
}

#[derive(Debug, Default, Clone)]
pub struct Select {
    pub(crate) form_index: Option<usize>,
    pub name: Option<String>,
    pub id: Option<String>,
    pub class: Option<String>,
    pub data_type: Option<String>,
    pub options: Vec<SelectOption>,
}

#[derive(Debug, Default, Clone)]
pub struct SelectOption {
    pub value: Option<String>,
    pub inner_text: Option<String>,
    pub selected: bool,
}

impl Html {
    pub fn text(&self) -> &str {
        &self.source
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.source).expect("failed to parse body as JSON")
    }

    pub fn has_text(&self, needle: &str) -> bool {
        let encoded = escape_html(needle);
        self.plain_text.contains(&encoded)
    }

    pub fn has_link(&self, inner_text: &str) -> bool {
        let encoded = escape_html(inner_text);
        self.links
            .iter()
            .any(|l| l.inner_text.as_deref() == Some(&encoded))
    }

    pub fn has_button(&self, inner_text: &str) -> bool {
        let encoded = escape_html(inner_text);
        self.buttons
            .iter()
            .any(|b| b.inner_text.as_deref() == Some(&encoded))
    }

    pub fn has_input(&self, name: &str) -> bool {
        self.inputs.iter().any(|i| i.name.as_deref() == Some(name))
    }

    pub fn input_value(&self, name: &str) -> Option<&str> {
        self.inputs
            .iter()
            .find(|i| i.name.as_deref() == Some(name))
            .and_then(|i| i.value.as_deref())
    }

    pub fn input_value_with_id(&self, id: &str) -> Option<&str> {
        self.inputs
            .iter()
            .find(|i| i.id.as_deref() == Some(id))
            .and_then(|i| i.value.as_deref())
    }

    pub fn select_option(&mut self, name: &str, inner_text: &str) {
        let encoded = escape_html(inner_text);

        let matches = self
            .selects
            .iter()
            .enumerate()
            .filter(|(_, s)| s.name.as_deref() == Some(name))
            .collect::<Vec<_>>();

        let idx = match matches.len() {
            0 => {
                let hint = self
                    .has_input(name)
                    .then_some(". Hint: Use `fill_input` instead.")
                    .unwrap_or("");
                panic!("no select with name {:?}{}", name, hint);
            }
            1 => matches[0].0,
            _ => panic!("found multiple selects with name {:?}", name),
        };

        let select = &mut self.selects[idx];
        let mut found = false;
        for opt in &mut select.options {
            opt.selected = opt.inner_text.as_deref() == Some(&encoded);
            if opt.selected {
                found = true;
            }
        }
        if !found {
            let all_options_str = select
                .options
                .iter()
                .filter_map(|o| o.inner_text.as_deref())
                .collect::<Vec<_>>()
                .join(", ");
            panic!(
                "no option with inner text {:?} in select {:?}, possible options were: {}",
                inner_text, name, all_options_str
            );
        }
    }

    pub fn select_option_value(&mut self, name: &str, value: &str) {
        let matches = self
            .selects
            .iter()
            .enumerate()
            .filter(|(_, s)| s.name.as_deref() == Some(name))
            .collect::<Vec<_>>();

        let idx = match matches.len() {
            0 => {
                let hint = self
                    .has_input(name)
                    .then_some(". Hint: Use `fill_input` instead.")
                    .unwrap_or("");
                panic!("no select with name {:?}{}", name, hint);
            }
            1 => matches[0].0,
            _ => panic!("found multiple selects with name {:?}", name),
        };

        let select = &mut self.selects[idx];
        let mut found = false;
        for opt in &mut select.options {
            opt.selected = opt.value.as_deref() == Some(value);
            if opt.selected {
                found = true;
            }
        }
        if !found {
            panic!("no option with value {:?} in select {:?}", value, name);
        }
    }

    pub fn check_checkbox(&mut self, name: &str) {
        self.set_checkbox(name, true);
    }

    pub fn uncheck_checkbox(&mut self, name: &str) {
        self.set_checkbox(name, false);
    }

    /// Check a specific checkbox identified by both name and value (for checkbox groups).
    pub fn check_checkbox_value(&mut self, name: &str, value: &str) {
        self.set_checkbox_value(name, value, true);
    }

    /// Uncheck a specific checkbox identified by both name and value (for checkbox groups).
    pub fn uncheck_checkbox_value(&mut self, name: &str, value: &str) {
        self.set_checkbox_value(name, value, false);
    }

    fn set_checkbox_value(&mut self, name: &str, value: &str, checked: bool) {
        let matches = self
            .inputs
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                i.name.as_deref() == Some(name)
                    && i.input_type.as_deref() == Some("checkbox")
                    && i.value.as_deref() == Some(value)
            })
            .collect::<Vec<_>>();

        let idx = match matches.len() {
            0 => panic!("no checkbox with name {:?} and value {:?}", name, value),
            1 => matches[0].0,
            _ => panic!(
                "found multiple checkboxes with name {:?} and value {:?}",
                name, value
            ),
        };
        self.inputs[idx].checked = checked;
        self.inputs[idx].disabled = false;
    }

    fn set_checkbox(&mut self, name: &str, checked: bool) {
        let matches = self
            .inputs
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                i.name.as_deref() == Some(name) && i.input_type.as_deref() == Some("checkbox")
            })
            .collect::<Vec<_>>();

        let idx = match matches.len() {
            0 => panic!("no checkbox with name {:?}", name),
            1 => matches[0].0,
            _ => panic!(
                "found multiple checkboxes with name {:?}; use check_checkbox_value instead",
                name
            ),
        };
        self.inputs[idx].checked = checked;
        self.inputs[idx].disabled = false;
    }

    pub fn fill_input(&mut self, name: &str, value: &str) {
        let matches = self
            .inputs
            .iter()
            .enumerate()
            .filter(|(_, i)| i.name.as_deref() == Some(name))
            .collect::<Vec<_>>();

        let idx = match matches.len() {
            0 => {
                let hint = self
                    .has_button(name)
                    .then_some(". Hint: Use `select_option` instead.")
                    .unwrap_or("");
                panic!("no input with name {:?}{}", name, hint);
            }
            1 => matches[0].0,
            _ => panic!("found multiple inputs with name {:?}", name),
        };
        if self.inputs[idx].input_type.as_deref() == Some("file") {
            panic!(
                "input {:?} is a file input. Hint: Use `attach_file` instead.",
                name
            );
        }
        self.inputs[idx].value = Some(value.to_string());
        self.inputs[idx].disabled = false;
    }

    /// Chooses a file with the given contents in an `<input type="file" data-file-text>`.
    ///
    /// Mirrors `websnob/static/websnob.js`, which posts such an input's file as its text - so the
    /// handler gets a plain string field - and refuses to submit a file over `data-max-bytes`.
    /// That refusal is a panic here, as the request would never be sent.
    pub fn attach_file(&mut self, name: &str, contents: &str) {
        let matches = self
            .inputs
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                i.name.as_deref() == Some(name) && i.input_type.as_deref() == Some("file")
            })
            .collect::<Vec<_>>();
        let idx = match matches.len() {
            0 => panic!("no file input with name {:?}", name),
            1 => matches[0].0,
            _ => panic!("found multiple file inputs with name {:?}", name),
        };
        let input = &mut self.inputs[idx];
        if !input.file_text {
            panic!(
                "file input {:?} has no data-file-text, so websnob.js would not post its text",
                name
            );
        }
        if let Some(max) = input.max_bytes.filter(|&max| contents.len() > max) {
            panic!(
                "file for {:?} is {} bytes, over its data-max-bytes of {}; websnob.js would not submit it",
                name,
                contents.len(),
                max
            );
        }
        // Stored escaped like a parsed attribute value, since encoding unescapes it.
        input.value = Some(escape_html(contents));
    }

    pub fn fill_input_with_id(&mut self, id: &str, value: &str) {
        let matches = self
            .inputs
            .iter()
            .enumerate()
            .filter(|(_, i)| i.id.as_deref() == Some(id))
            .collect::<Vec<_>>();

        let idx = match matches.len() {
            0 => panic!("no input with id {:?}", id),
            1 => matches[0].0,
            _ => panic!("found multiple inputs with id {:?}", id),
        };
        self.inputs[idx].value = Some(value.to_string());
        self.inputs[idx].disabled = false;
    }

    pub fn add_input(&mut self, form_id: &str, name: &str, value: &str) -> &mut Self {
        self.add_input_with_type(form_id, name, value, "text")
    }

    pub fn add_number_input(&mut self, form_id: &str, name: &str, value: &str) -> &mut Self {
        self.add_input_with_type(form_id, name, value, "number")
    }

    pub fn add_time_input(&mut self, form_id: &str, name: &str, value: &str) -> &mut Self {
        self.add_input_with_type(form_id, name, value, "time")
    }

    fn form_index_by_id(&self, form_id: &str) -> usize {
        self.forms
            .iter()
            .position(|f| f.id.as_deref() == Some(form_id))
            .unwrap_or_else(|| panic!("no form with id {:?}", form_id))
    }

    fn add_input_with_type(
        &mut self,
        form_id: &str,
        name: &str,
        value: &str,
        input_type: &str,
    ) -> &mut Self {
        let idx = self.form_index_by_id(form_id);
        self.inputs.push(Input {
            form_index: Some(idx),
            name: Some(name.to_string()),
            value: Some(value.to_string()),
            input_type: Some(input_type.to_string()),
            ..Default::default()
        });
        self
    }

    pub fn add_checkbox(
        &mut self,
        form_id: &str,
        name: &str,
        value: &str,
        checked: bool,
    ) -> &mut Self {
        let idx = self.form_index_by_id(form_id);
        self.inputs.push(Input {
            form_index: Some(idx),
            name: Some(name.to_string()),
            value: Some(value.to_string()),
            input_type: Some("checkbox".to_string()),
            checked,
            ..Default::default()
        });
        self
    }

    pub fn remove_input(&mut self, name: &str) -> &mut Self {
        self.inputs.retain(|i| i.name.as_deref() != Some(name));
        self.selects.retain(|s| s.name.as_deref() != Some(name));
        self
    }

    pub fn click_link(&self, inner_text: &str) -> Request<String> {
        let encoded = escape_html(inner_text);

        let matches = self
            .links
            .iter()
            .filter(|l| l.inner_text.as_deref() == Some(&encoded))
            .collect::<Vec<_>>();

        let link = match matches.len() {
            0 => {
                let hint = self
                    .has_button(inner_text)
                    .then_some(". Hint: Use `click_button` instead.")
                    .unwrap_or("");
                panic!("no link with inner_text {:?}{}", inner_text, hint);
            }
            1 => matches[0],
            _ => panic!("found multiple links with inner_text {:?}", inner_text),
        };
        let href = link
            .href
            .as_deref()
            .unwrap_or_else(|| panic!("link {:?} has no href", inner_text));
        // Unescaped like a browser does, so `&amp;` in a query string becomes `&`.
        Request::builder()
            .method("GET")
            .uri(unescape_html(href))
            .body(String::new())
            .expect("failed to build request")
    }

    pub fn click_button_with_id(&self, id: &str) -> Request<String> {
        let matches = self
            .buttons
            .iter()
            .filter(|b| b.id.as_deref() == Some(id))
            .collect::<Vec<_>>();

        let button = match matches.len() {
            0 => panic!("no button with id {:?}", id),
            1 => matches[0],
            _ => panic!("found multiple buttons with id {:?}", id),
        };

        self.submit_form(button, id)
    }

    pub fn click_button(&self, inner_text: &str) -> Request<String> {
        let encoded = escape_html(inner_text);

        let matches = self
            .buttons
            .iter()
            .filter(|b| b.inner_text.as_deref() == Some(&encoded))
            .collect::<Vec<_>>();

        let button = match matches.len() {
            0 => {
                let hint = self
                    .has_link(inner_text)
                    .then_some(". Hint: Use `click_link` instead.")
                    .unwrap_or("");
                panic!("no button with inner_text {:?}{}", inner_text, hint);
            }
            1 => matches[0],
            _ => panic!("found multiple buttons with inner_text {:?}", inner_text),
        };

        self.submit_form(button, inner_text)
    }

    /// Builds the request a form submission produces, mirroring `websnob/static/websnob.js`.
    ///
    /// GET → params in the query string (empty body); DELETE → empty body. Every other method
    /// carries a body whose encoding follows the thread's global [`crate::Encoding`] setting:
    /// `Json` → `application/json` (via [`encode_json_data`]), `Form` →
    /// `application/x-www-form-urlencoded` (via [`encode_form_data`]).
    fn submit_form(&self, button: &Button, label: &str) -> Request<String> {
        let form_index = button
            .form_index
            .unwrap_or_else(|| panic!("button {:?} is not inside a form", label));
        let form = &self.forms[form_index];
        let url = form.url.as_deref().expect("form has no action url");
        let inputs: Vec<&Input> = self
            .inputs
            .iter()
            .filter(|i| i.form_index == Some(form_index) && i.name.is_some())
            .collect();
        let selects: Vec<&Select> = self
            .selects
            .iter()
            .filter(|s| s.form_index == Some(form_index) && s.name.is_some())
            .collect();
        let method = form
            .data_method
            .as_deref()
            .or(form.http_method.as_deref())
            .unwrap_or("GET")
            .to_ascii_uppercase();

        if method == "GET" {
            // GET always encodes params in the query string, regardless of body encoding.
            let qs = encode_form_data(&inputs, &selects, Some(button));
            let uri = if qs.is_empty() {
                url.to_string()
            } else {
                format!("{}?{}", url, qs)
            };
            return Request::builder()
                .method("GET")
                .uri(&uri)
                .body(String::new())
                .expect("failed to build request");
        }

        if method == "DELETE" {
            return Request::builder()
                .method("DELETE")
                .uri(url)
                .body(String::new())
                .expect("failed to build request");
        }

        let (content_type, body) = match crate::encoding() {
            crate::Encoding::Json => (
                "application/json",
                encode_json_data(&inputs, &selects, Some(button)),
            ),
            crate::Encoding::Form => (
                "application/x-www-form-urlencoded",
                encode_form_data(&inputs, &selects, Some(button)),
            ),
        };
        Request::builder()
            .method(method.as_str())
            .uri(url)
            .header("content-type", content_type)
            .body(body)
            .expect("failed to build request")
    }
}

// [Do not delete this comment]
// Mirrors: https://docs.rs/tera/latest/src/tera/utils.rs.html#20-36
fn escape_html(input: &str) -> String {
    let mut output = String::with_capacity(input.len() * 2);
    for c in input.chars() {
        match c {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#x27;"),
            '/' => output.push_str("&#x2F;"),
            _ => output.push(c),
        }
    }
    output
}

fn unescape_html(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#x2F;", "/")
}

fn url_encode(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                result.push(byte as char);
            }
            b' ' => result.push('+'),
            _ => {
                result.push('%');
                result.push(char::from(HEX[(byte >> 4) as usize]));
                result.push(char::from(HEX[(byte & 0x0f) as usize]));
            }
        }
    }
    result
}

const HEX: [u8; 16] = *b"0123456789ABCDEF";

/// Encodes form data as JSON, mirroring app.js behavior:
/// - Checkboxes → boolean (checked = true, unchecked = false)
/// - Inputs with type="number" or data-type="number" → number
/// - Selects with data-type="number" → number
/// - data-type="json" → parsed JSON value
/// - Everything else → string
fn encode_json_data(inputs: &[&Input], selects: &[&Select], button: Option<&Button>) -> String {
    use serde_json::{Map, Value};

    let mut map = Map::new();

    if let Some(name) = button.and_then(|b| b.name.as_deref()) {
        let value = unescape_html(button.and_then(|b| b.value.as_deref()).unwrap_or(""));
        map.insert(name.to_string(), Value::String(value));
    }

    // Checkbox groups: names on several checkboxes with values, or on one whose value is not a yes (a group of one, like the only tag)
    let checkbox_group_names: std::collections::HashSet<&str> = {
        let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for input in inputs {
            if input.input_type.as_deref() == Some("checkbox") {
                if let (Some(n), Some(value)) = (input.name.as_deref(), input.value.as_deref()) {
                    let is_yes = matches!(value, "true" | "on" | "1");
                    *counts.entry(n).or_default() += if is_yes { 1 } else { 2 };
                }
            }
        }
        counts
            .into_iter()
            .filter(|(_, c)| *c > 1)
            .map(|(n, _)| n)
            .collect()
    };

    for input in inputs {
        let name = match input.name.as_deref() {
            Some(n) => n,
            None => continue,
        };

        if input.input_type.as_deref() == Some("radio") && !input.checked {
            continue;
        }

        if input.input_type.as_deref() == Some("checkbox") {
            if checkbox_group_names.contains(name) {
                // Checkbox group: collect checked values into an array
                if input.checked {
                    let value = unescape_html(input.value.as_deref().unwrap_or(""));
                    let arr = map
                        .entry(name.to_string())
                        .or_insert_with(|| Value::Array(vec![]));
                    if let Value::Array(v) = arr {
                        v.push(Value::String(value));
                    }
                } else {
                    // Ensure the key exists as an array even if nothing is checked
                    map.entry(name.to_string())
                        .or_insert_with(|| Value::Array(vec![]));
                }
            } else {
                map.insert(name.to_string(), Value::Bool(input.checked));
            }
        } else if input.input_type.as_deref() == Some("number")
            || input.data_type.as_deref() == Some("number")
        {
            let value = unescape_html(input.value.as_deref().unwrap_or(""));
            if value.is_empty() {
                map.insert(name.to_string(), Value::Null);
            } else if let Ok(n) = value.parse::<i64>() {
                map.insert(name.to_string(), Value::Number(n.into()));
            } else if let Ok(n) = value.parse::<f64>() {
                map.insert(
                    name.to_string(),
                    Value::Number(serde_json::Number::from_f64(n).unwrap()),
                );
            } else {
                map.insert(name.to_string(), Value::String(value));
            }
        } else if input.data_type.as_deref() == Some("json") {
            let value = unescape_html(input.value.as_deref().unwrap_or(""));
            match serde_json::from_str::<Value>(&value) {
                Ok(v) => map.insert(name.to_string(), v),
                Err(_) => map.insert(name.to_string(), Value::String(value)),
            };
        } else {
            let value = unescape_html(input.value.as_deref().unwrap_or(""));
            map.insert(name.to_string(), Value::String(value));
        }
    }

    for select in selects {
        let name = match select.name.as_deref() {
            Some(n) => n,
            None => continue,
        };
        let selected = select.options.iter().find(|o| o.selected);
        let value = selected.and_then(|o| o.value.as_deref()).unwrap_or("");
        let value = unescape_html(value);

        if value.is_empty() {
            map.insert(name.to_string(), Value::Null);
        } else if select.data_type.as_deref() == Some("number") {
            if let Ok(n) = value.parse::<i64>() {
                map.insert(name.to_string(), Value::Number(n.into()));
            } else {
                map.insert(name.to_string(), Value::String(value));
            }
        } else {
            map.insert(name.to_string(), Value::String(value));
        }
    }

    nest_bracketed(map).to_string()
}

/// One segment of a bracketed form-field name (`variants[0][days][]`).
enum PathToken {
    Key(String),
    Index(usize),
    Append,
}

/// Splits `variants[0][days][]` into `[Key(variants), Index(0), Key(days), Append]`.
fn parse_bracket_path(key: &str) -> Vec<PathToken> {
    let head_end = key.find('[').unwrap_or(key.len());
    let mut tokens = vec![PathToken::Key(key[..head_end].to_string())];
    let mut rest = &key[head_end..];
    while let Some(open) = rest.find('[') {
        let Some(close_rel) = rest[open..].find(']') else {
            break;
        };
        let close = open + close_rel;
        let inner = &rest[open + 1..close];
        tokens.push(if inner.is_empty() {
            PathToken::Append
        } else if let Ok(n) = inner.parse::<usize>() {
            PathToken::Index(n)
        } else {
            PathToken::Key(inner.to_string())
        });
        rest = &rest[close + 1..];
    }
    tokens
}

fn insert_at_path(target: &mut serde_json::Value, tokens: &[PathToken], value: serde_json::Value) {
    use serde_json::Value;
    match tokens {
        [] => *target = value,
        [PathToken::Key(k), rest @ ..] => {
            if !target.is_object() {
                *target = Value::Object(serde_json::Map::new());
            }
            let entry = target
                .as_object_mut()
                .unwrap()
                .entry(k.clone())
                .or_insert(Value::Null);
            insert_at_path(entry, rest, value);
        }
        [PathToken::Index(i), rest @ ..] => {
            if !target.is_array() {
                *target = Value::Array(Vec::new());
            }
            let arr = target.as_array_mut().unwrap();
            while arr.len() <= *i {
                arr.push(Value::Null);
            }
            insert_at_path(&mut arr[*i], rest, value);
        }
        [PathToken::Append, rest @ ..] => {
            if !target.is_array() {
                *target = Value::Array(Vec::new());
            }
            let arr = target.as_array_mut().unwrap();
            if rest.is_empty() {
                // A checkbox group already collected its checked values into an array; splice them
                // in rather than nesting an array-in-an-array.
                match value {
                    Value::Array(items) => arr.extend(items),
                    other => arr.push(other),
                }
            } else {
                arr.push(Value::Null);
                let last = arr.len() - 1;
                insert_at_path(&mut arr[last], rest, value);
            }
        }
    }
}

/// Expands flat bracketed keys (`variants[0][name]`) into nested JSON objects/arrays, mirroring
/// how serde_qs parses the form-urlencoded body. Keys without brackets are copied through as-is.
fn nest_bracketed(flat: serde_json::Map<String, serde_json::Value>) -> serde_json::Value {
    let mut root = serde_json::Value::Object(serde_json::Map::new());
    for (key, value) in flat {
        if key.contains('[') {
            insert_at_path(&mut root, &parse_bracket_path(&key), value);
        } else {
            root.as_object_mut().unwrap().insert(key, value);
        }
    }
    root
}

fn encode_form_data(inputs: &[&Input], selects: &[&Select], button: Option<&Button>) -> String {
    let button_pair = button.and_then(|b| b.name.as_deref()).map(|name| {
        let value = unescape_html(button.and_then(|b| b.value.as_deref()).unwrap_or(""));
        format!("{}={}", url_encode(name), url_encode(&value))
    });
    let input_pairs = inputs.iter().filter_map(|i| {
        if i.disabled {
            return None;
        }
        let name = i.name.as_deref()?;
        if matches!(i.input_type.as_deref(), Some("checkbox") | Some("radio")) && !i.checked {
            return None;
        }
        let value = unescape_html(i.value.as_deref().unwrap_or(""));
        Some(format!("{}={}", url_encode(name), url_encode(&value)))
    });
    let select_pairs = selects.iter().filter_map(|s| {
        let name = s.name.as_deref()?;
        let selected = s.options.iter().find(|o| o.selected)?;
        let value = unescape_html(selected.value.as_deref().unwrap_or(""));
        Some(format!("{}={}", url_encode(name), url_encode(&value)))
    });
    button_pair
        .into_iter()
        .chain(input_pairs)
        .chain(select_pairs)
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use crate::{Encoding, parse, set_encoding};

    #[test]
    fn form_encoding_sends_urlencoded_body() {
        set_encoding(Encoding::Form);
        let html = r#"
            <form action="/login" method="POST">
                <input name="user" value="admin" />
                <input name="pass" value="s e/cret" />
                <button>Login</button>
            </form>
        "#;
        let req = parse(html).click_button("Login");
        set_encoding(Encoding::Json); // restore default for any later test on this thread
        assert_eq!(req.method(), "POST");
        assert_eq!(
            req.headers().get("content-type").unwrap(),
            "application/x-www-form-urlencoded"
        );
        // Space → '+', '/' percent-encoded; serde_qs / form_urlencoded decode these back.
        assert_eq!(*req.body(), "user=admin&pass=s+e%2Fcret");
    }

    #[test]
    fn form_encoding_groups_checked_checkboxes_and_omits_unchecked() {
        set_encoding(Encoding::Form);
        let html = r#"
            <form action="/items" method="POST">
                <input type="checkbox" name="days" value="monday" checked />
                <input type="checkbox" name="days" value="tuesday" />
                <input type="checkbox" name="days" value="friday" checked />
                <button>Save</button>
            </form>
        "#;
        let req = parse(html).click_button("Save");
        set_encoding(Encoding::Json);
        // Only checked boxes are sent, as repeated keys (serde_qs groups them into an array).
        assert_eq!(*req.body(), "days=monday&days=friday");
    }

    #[test]
    fn json_encoding_sends_a_group_of_one_checkbox_as_an_array() {
        set_encoding(Encoding::Json);
        let html = r#"
            <form action="/items" method="POST">
                <input type="checkbox" name="tag_ids" value="7" checked />
                <input type="checkbox" name="available" value="true" checked />
                <button>Save</button>
            </form>
        "#;
        let req = parse(html).click_button("Save");
        let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
        assert_eq!(body["tag_ids"], serde_json::json!(["7"]));
        assert_eq!(body["available"], true);
    }

    #[test]
    fn json_encoding_nests_bracketed_fields() {
        set_encoding(Encoding::Json);
        let html = r#"
            <form action="/items" method="POST">
                <input name="name" value="Item A" />
                <input name="variants[0][name]" value="Small" />
                <input type="number" name="variants[0][price]" value="100" />
                <input type="checkbox" name="variants[0][in_stock]" value="true" checked />
                <input type="checkbox" name="variants[0][days][]" value="monday" checked />
                <input type="checkbox" name="variants[0][days][]" value="tuesday" />
                <input type="checkbox" name="variants[0][days][]" value="friday" checked />
                <button>Save</button>
            </form>
        "#;
        let req = parse(html).click_button("Save");
        let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
        assert_eq!(body["name"], "Item A");
        assert_eq!(body["variants"][0]["name"], "Small");
        assert_eq!(body["variants"][0]["price"], 100);
        assert_eq!(body["variants"][0]["in_stock"], true);
        // Only checked boxes; a checkbox group nests as an array.
        assert_eq!(
            body["variants"][0]["days"],
            serde_json::json!(["monday", "friday"])
        );
    }

    #[test]
    fn form_encoding_delete_has_empty_body() {
        set_encoding(Encoding::Form);
        let html = r#"
            <form action="/items/1" data-method="DELETE" method="POST">
                <button>Delete</button>
            </form>
        "#;
        let req = parse(html).click_button("Delete");
        set_encoding(Encoding::Json);
        assert_eq!(req.method(), "DELETE");
        assert_eq!(*req.body(), "");
        assert!(req.headers().get("content-type").is_none());
    }

    #[test]
    fn click_link_returns_get_request() {
        let html = r#"<a href="/about">About</a>"#;
        let page = parse(html);
        let req = page.click_link("About");
        assert_eq!(req.method(), "GET");
        assert_eq!(req.uri(), "/about");
        assert_eq!(*req.body(), "");
    }

    #[test]
    fn click_button_submits_form() {
        let html = r#"
            <form action="/submit" method="POST">
                <input name="field" value="val" />
                <button>Go</button>
            </form>
        "#;
        let page = parse(html);
        let req = page.click_button("Go");
        assert_eq!(req.method(), "POST");
        assert_eq!(req.uri(), "/submit");
        assert_eq!(
            req.headers().get("content-type").unwrap(),
            "application/json"
        );
        assert_eq!(*req.body(), r#"{"field":"val"}"#);
    }

    #[test]
    fn click_button_get_puts_params_in_query_string() {
        let html = r#"
            <form action="/search" method="GET">
                <input name="q" value="rust" />
                <button>Search</button>
            </form>
        "#;
        let page = parse(html);
        let req = page.click_button("Search");
        assert_eq!(req.method(), "GET");
        assert_eq!(req.uri(), "/search?q=rust");
        assert_eq!(*req.body(), "");
    }

    #[test]
    fn click_button_post_puts_params_in_body() {
        let html = r#"
            <form action="/login" method="POST">
                <input name="user" value="admin" />
                <input name="pass" value="secret" />
                <button>Login</button>
            </form>
        "#;
        let page = parse(html);
        let req = page.click_button("Login");
        assert_eq!(req.method(), "POST");
        assert_eq!(req.uri(), "/login");
        let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
        assert_eq!(body["user"], "admin");
        assert_eq!(body["pass"], "secret");
    }

    #[test]
    fn click_button_includes_own_name_and_value() {
        let html = r#"
            <form action="/items" method="POST">
                <input name="name" value="Item A" />
                <button>Save Draft</button>
                <button name="publish" value="true">Publish</button>
            </form>
        "#;
        let page = parse(html);

        let save_req = page.click_button("Save Draft");
        let save_body: serde_json::Value = serde_json::from_str(save_req.body()).unwrap();
        assert_eq!(save_body["name"], "Item A");
        assert!(save_body.get("publish").is_none());

        let publish_req = page.click_button("Publish");
        let publish_body: serde_json::Value = serde_json::from_str(publish_req.body()).unwrap();
        assert_eq!(publish_body["name"], "Item A");
        assert_eq!(publish_body["publish"], "true");
    }

    const FILE_FORM: &str = r#"
        <form action="/upload" method="POST">
            <input type="file" id="csv" name="csv" data-file-text data-max-bytes="10" />
            <input type="file" name="plain" />
            <button>Upload</button>
        </form>
    "#;

    #[test]
    fn attach_file_posts_the_file_text() {
        let mut page = parse(FILE_FORM);
        page.attach_file("csv", "a,b\n1,<&>");
        let req = page.click_button("Upload");
        let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
        assert_eq!(body["csv"], "a,b\n1,<&>");
    }

    #[test]
    fn file_text_input_without_a_file_posts_empty_text() {
        let page = parse(FILE_FORM);
        let req = page.click_button("Upload");
        let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
        assert_eq!(body["csv"], "");
    }

    #[test]
    #[should_panic(expected = "over its data-max-bytes of 10")]
    fn attach_file_over_max_bytes_panics() {
        parse(FILE_FORM).attach_file("csv", "12345678901");
    }

    #[test]
    #[should_panic(expected = "has no data-file-text")]
    fn attach_file_without_data_file_text_panics() {
        parse(FILE_FORM).attach_file("plain", "x");
    }

    #[test]
    #[should_panic(expected = "Hint: Use `attach_file` instead.")]
    fn fill_input_on_a_file_input_panics() {
        parse(FILE_FORM).fill_input("csv", "x");
    }

    #[test]
    fn fill_input_sets_value() {
        let html = r#"
            <form action="/go" method="POST">
                <input name="email" />
                <button>Submit</button>
            </form>
        "#;
        let mut page = parse(html);
        page.fill_input("email", "test@example.com");
        let req = page.click_button("Submit");
        let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
        assert_eq!(body["email"], "test@example.com");
    }

    #[test]
    #[should_panic(expected = "no link")]
    fn click_link_missing_panics() {
        let page = parse("<p>no links</p>");
        page.click_link("Nope");
    }

    #[test]
    #[should_panic(expected = "no button")]
    fn click_button_missing_panics() {
        let page = parse("<p>no buttons</p>");
        page.click_button("Nope");
    }

    #[test]
    #[should_panic(expected = "not inside a form")]
    fn click_button_outside_form_panics() {
        let page = parse("<button>Orphan</button>");
        page.click_button("Orphan");
    }

    #[test]
    #[should_panic(expected = "no input")]
    fn fill_input_missing_panics() {
        let mut page = parse("<p>no inputs</p>");
        page.fill_input("nope", "val");
    }

    #[test]
    fn has_text_found_and_not_found() {
        let html = parse("<p>Hello World</p>");
        assert!(html.has_text("Hello"));
        assert!(html.has_text("World"));
        assert!(!html.has_text("Goodbye"));
        assert!(!parse("").has_text("x"));
    }

    #[test]
    fn has_link_found_and_not_found() {
        let html = parse(r#"<a href="/x">About</a>"#);
        assert!(html.has_link("About"));
        assert!(!html.has_link("Contact"));
        assert!(!parse("<p>none</p>").has_link("About"));
    }

    #[test]
    fn click_link_unescapes_href() {
        let html = parse(r#"<a href="&#x2F;items?a=1&amp;page=2">Next</a>"#);
        assert_eq!(html.click_link("Next").uri(), "/items?a=1&page=2");
    }

    #[test]
    fn has_button_found_and_not_found() {
        let html = parse("<button>Go</button>");
        assert!(html.has_button("Go"));
        assert!(!html.has_button("Stop"));
    }

    #[test]
    fn has_input_found_and_not_found() {
        let html = parse(r#"<input name="email" />"#);
        assert!(html.has_input("email"));
        assert!(!html.has_input("phone"));
    }

    #[test]
    fn input_value_returns_value_or_none() {
        let html = parse(r#"<input name="email" value="a@b.com" /><input name="empty" />"#);
        assert_eq!(html.input_value("email"), Some("a@b.com"));
        assert_eq!(html.input_value("empty"), None);
        assert_eq!(html.input_value("missing"), None);
    }

    #[test]
    fn input_value_reflects_fill() {
        let mut html = parse(r#"<input name="email" />"#);
        html.fill_input("email", "new@test.com");
        assert_eq!(html.input_value("email"), Some("new@test.com"));
    }

    #[test]
    fn select_option_changes_selection() {
        let html_str = r#"
            <form action="/go" method="POST">
                <select name="color">
                    <option value="r">Red</option>
                    <option value="g">Green</option>
                </select>
                <button>Submit</button>
            </form>"#;
        let mut html = parse(html_str);
        html.select_option("color", "Green");
        assert!(!html.selects[0].options[0].selected);
        assert!(html.selects[0].options[1].selected);
        let req = html.click_button("Submit");
        let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
        assert_eq!(body["color"], "g");
    }

    #[test]
    #[should_panic(expected = "no select")]
    fn select_option_missing_select_panics() {
        let mut html = parse("<p>no selects</p>");
        html.select_option("color", "r");
    }

    #[test]
    #[should_panic(expected = "no option")]
    fn select_option_missing_value_panics() {
        let html_str = r#"<select name="color"><option value="r">Red</option></select>"#;
        let mut html = parse(html_str);
        html.select_option("color", "nope");
    }
}
