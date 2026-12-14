use std::fmt::Display;
use std::str::FromStr;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Deserializes an HTML form select with an empty-string "None" option into `Option<T>`.
/// Use on `Insertable` structs where the field is `Option<T>`.
///
/// Dual-format, since the same models are fed by both transports:
/// - Browser forms (`application/x-www-form-urlencoded`, parsed by serde_qs) submit every
///   value as a string — an unselected "None" option sends `""`.
/// - JSON callers (and the pagesnob test client) send a native number or `null`.
///
/// So this accepts `""`, `null`, or missing → `None`; a numeric string or a native number →
/// `Some(parsed_value)`.
///
/// ```rust,ignore
/// #[serde(default, deserialize_with = "websnob::deserialize::empty_string_as_none")]
/// pub area_id: Option<i64>,
/// ```
pub fn empty_string_as_none<'de, T, D>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr + DeserializeOwned,
    T::Err: Display,
{
    match Value::deserialize(d)? {
        Value::Null => Ok(None),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::String(s) => s.parse::<T>().map(Some).map_err(serde::de::Error::custom),
        other => serde_json::from_value(other)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

/// Deserializes an HTML form select with an empty-string "None" option into `Option<Option<T>>`.
/// Use on `AsChangeset` structs where the field is `Option<Option<T>>` (Diesel's nullable update).
///
/// Dual-format like [`empty_string_as_none`]. A truly-missing field is handled by
/// `#[serde(default)]` (→ `None`, don't update) before this runs; this maps the *present* value:
///
/// - `null` → `None` (don't update — preserves the original JSON-API semantics)
/// - `""` → `Some(None)` (set column to NULL)
/// - numeric string or native number → `Some(Some(parsed_value))` (set column to value)
///
/// ```rust,ignore
/// #[serde(default, deserialize_with = "websnob::deserialize::empty_string_as_none_nested")]
/// pub area_id: Option<Option<i64>>,
/// ```
pub fn empty_string_as_none_nested<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr + DeserializeOwned,
    T::Err: Display,
{
    match Value::deserialize(d)? {
        Value::Null => Ok(None),
        Value::String(s) if s.trim().is_empty() => Ok(Some(None)),
        Value::String(s) => s
            .parse::<T>()
            .map(|v| Some(Some(v)))
            .map_err(serde::de::Error::custom),
        other => serde_json::from_value(other)
            .map(|v| Some(Some(v)))
            .map_err(serde::de::Error::custom),
    }
}

/// Like [`empty_string_as_none_nested`], but treats a present-but-empty value as "set to NULL"
/// on *both* transports.
///
/// Use this for an `AsChangeset` field backed by an HTML form input the user can clear, where
/// the form always submits the field. The two transports render an emptied input differently —
/// form-urlencoded sends `""`, while pagesnob/JSON sends a native `null` — so
/// [`empty_string_as_none_nested`] would clear the column under form and silently skip the
/// update under JSON. Here both mean the same thing:
///
/// - missing → `None` (don't update — via `#[serde(default)]`)
/// - `null` or `""` → `Some(None)` (set column to NULL)
/// - numeric string or native number → `Some(Some(parsed_value))`
///
/// ```rust,ignore
/// #[serde(default, deserialize_with = "websnob::deserialize::empty_or_null_as_none_nested")]
/// pub survey_sample_percent: Option<Option<f64>>,
/// ```
pub fn empty_or_null_as_none_nested<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr + DeserializeOwned,
    T::Err: Display,
{
    match Value::deserialize(d)? {
        Value::Null => Ok(Some(None)),
        Value::String(s) if s.trim().is_empty() => Ok(Some(None)),
        Value::String(s) => s
            .parse::<T>()
            .map(|v| Some(Some(v)))
            .map_err(serde::de::Error::custom),
        other => serde_json::from_value(other)
            .map(|v| Some(Some(v)))
            .map_err(serde::de::Error::custom),
    }
}

/// Deserializes a `Vec<T>` that may arrive either as a native JSON array (JSON API / pagesnob)
/// or as a JSON-encoded string inside a single form field.
///
/// The browser submits arrays-of-objects (e.g. uploaded file-blob metadata) via a hidden
/// `data-type="json"` input, so under form-urlencoded the whole array reaches the server as one
/// JSON string. JSON callers send a real array. Empty string, `null`, or missing → empty `Vec`.
///
/// ```rust,ignore
/// #[serde(default, deserialize_with = "websnob::deserialize::json_or_seq")]
/// pub new_file_blobs: Vec<NewFileBlob>,
/// ```
pub fn json_or_seq<'de, T, D>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    match Value::deserialize(d)? {
        Value::Null => Ok(Vec::new()),
        Value::String(s) if s.trim().is_empty() => Ok(Vec::new()),
        Value::String(s) => serde_json::from_str(&s).map_err(serde::de::Error::custom),
        other => serde_json::from_value(other).map_err(serde::de::Error::custom),
    }
}

/// Deserializes a single HTML checkbox into a `bool`.
///
/// Dual-format: a browser form submits a checked box as its string value (`value="true"` →
/// `"true"`) and omits it entirely when unchecked (so `#[serde(default)]` yields `false`); the
/// JSON test client / API may instead send an array of checked values (non-empty => true) or a
/// plain JSON bool. This accepts all three shapes.
///
/// ```rust,ignore
/// #[serde(default, deserialize_with = "websnob::deserialize::bool_from_checkbox")]
/// pub reward_is_per_passenger: bool,
/// ```
pub fn bool_from_checkbox<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    match Value::deserialize(d)? {
        Value::Bool(b) => Ok(b),
        Value::Array(arr) => Ok(!arr.is_empty()),
        Value::String(s) => Ok(s == "true"),
        other => Err(serde::de::Error::custom(format!(
            "expected bool, array, or string, got {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The browser now posts `application/x-www-form-urlencoded` (parsed by serde_qs), while the
    // pagesnob test client still posts JSON. These helpers must accept both, so each case is
    // checked through serde_qs (form) and serde_json::from_value (JSON).
    #[derive(Debug, Deserialize)]
    struct Opt {
        #[serde(default, deserialize_with = "empty_string_as_none")]
        area_id: Option<i64>,
    }

    #[derive(Debug, Deserialize)]
    struct OptNested {
        #[serde(default, deserialize_with = "empty_string_as_none_nested")]
        area_id: Option<Option<i64>>,
    }

    #[derive(Debug, Deserialize)]
    struct OptNestedClearing {
        #[serde(default, deserialize_with = "empty_or_null_as_none_nested")]
        percent: Option<Option<f64>>,
    }

    #[derive(Debug, Deserialize)]
    struct Seq {
        #[serde(default, deserialize_with = "json_or_seq")]
        ids: Vec<String>,
    }

    #[derive(Debug, Deserialize)]
    struct Flag {
        #[serde(default, deserialize_with = "bool_from_checkbox")]
        on: bool,
    }

    #[test]
    fn empty_string_as_none_form() {
        assert_eq!(serde_qs::from_str::<Opt>("area_id=").unwrap().area_id, None);
        assert_eq!(
            serde_qs::from_str::<Opt>("area_id=7").unwrap().area_id,
            Some(7)
        );
        assert_eq!(serde_qs::from_str::<Opt>("").unwrap().area_id, None);
    }

    #[test]
    fn empty_string_as_none_json() {
        assert_eq!(
            serde_json::from_value::<Opt>(serde_json::json!({"area_id": 7}))
                .unwrap()
                .area_id,
            Some(7)
        );
        assert_eq!(
            serde_json::from_value::<Opt>(serde_json::json!({"area_id": null}))
                .unwrap()
                .area_id,
            None
        );
        assert_eq!(
            serde_json::from_value::<Opt>(serde_json::json!({}))
                .unwrap()
                .area_id,
            None
        );
    }

    #[test]
    fn empty_string_as_none_nested_semantics() {
        // Absent → None (don't update); "" → Some(None) (set NULL); value → Some(Some(v)).
        assert_eq!(serde_qs::from_str::<OptNested>("").unwrap().area_id, None);
        assert_eq!(
            serde_qs::from_str::<OptNested>("area_id=").unwrap().area_id,
            Some(None)
        );
        assert_eq!(
            serde_qs::from_str::<OptNested>("area_id=7")
                .unwrap()
                .area_id,
            Some(Some(7))
        );
        // JSON null keeps the original "don't update" meaning.
        assert_eq!(
            serde_json::from_value::<OptNested>(serde_json::json!({"area_id": null}))
                .unwrap()
                .area_id,
            None
        );
        assert_eq!(
            serde_json::from_value::<OptNested>(serde_json::json!({"area_id": 7}))
                .unwrap()
                .area_id,
            Some(Some(7))
        );
    }

    #[test]
    fn json_or_seq_both_shapes() {
        // Form: a JSON-encoded string in one field.
        assert_eq!(
            serde_qs::from_str::<Seq>("ids=%5B%221%22%2C%222%22%5D")
                .unwrap()
                .ids,
            vec!["1", "2"]
        );
        assert_eq!(
            serde_qs::from_str::<Seq>("ids=").unwrap().ids,
            Vec::<String>::new()
        );
        assert_eq!(
            serde_qs::from_str::<Seq>("").unwrap().ids,
            Vec::<String>::new()
        );
        // JSON: a native array.
        assert_eq!(
            serde_json::from_value::<Seq>(serde_json::json!({"ids": ["1", "2"]}))
                .unwrap()
                .ids,
            vec!["1", "2"]
        );
    }

    #[test]
    fn bool_from_checkbox_both_shapes() {
        assert!(serde_qs::from_str::<Flag>("on=true").unwrap().on);
        assert!(!serde_qs::from_str::<Flag>("").unwrap().on); // unchecked → absent → default false
        assert!(
            serde_json::from_value::<Flag>(serde_json::json!({"on": ["x"]}))
                .unwrap()
                .on
        );
        assert!(
            !serde_json::from_value::<Flag>(serde_json::json!({"on": []}))
                .unwrap()
                .on
        );
        assert!(
            serde_json::from_value::<Flag>(serde_json::json!({"on": true}))
                .unwrap()
                .on
        );
    }

    // Both transports must agree that an emptied form input clears the column: form-urlencoded
    // sends `""`, pagesnob/JSON sends `null`.
    #[test]
    fn empty_or_null_as_none_nested_clears_on_both_transports() {
        assert_eq!(
            serde_qs::from_str::<OptNestedClearing>("percent=")
                .unwrap()
                .percent,
            Some(None)
        );
        assert_eq!(
            serde_json::from_value::<OptNestedClearing>(serde_json::json!({ "percent": null }))
                .unwrap()
                .percent,
            Some(None)
        );
    }

    #[test]
    fn empty_or_null_as_none_nested_sets_and_skips() {
        assert_eq!(
            serde_qs::from_str::<OptNestedClearing>("percent=12.5")
                .unwrap()
                .percent,
            Some(Some(12.5))
        );
        assert_eq!(
            serde_json::from_value::<OptNestedClearing>(serde_json::json!({ "percent": 12.5 }))
                .unwrap()
                .percent,
            Some(Some(12.5))
        );
        // Absent field → don't update.
        assert_eq!(
            serde_qs::from_str::<OptNestedClearing>("").unwrap().percent,
            None
        );
        assert_eq!(
            serde_json::from_value::<OptNestedClearing>(serde_json::json!({}))
                .unwrap()
                .percent,
            None
        );
    }
}
