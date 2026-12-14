use std::cell::Cell;

/// How pagesnob encodes a non-GET form submission body — mirroring the two transports the
/// browser's `websnob.js` can produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// `application/json` (checkboxes grouped into arrays, numbers/`data-type="json"` parsed).
    Json,
    /// `application/x-www-form-urlencoded` (repeated field names, everything a string; the server
    /// groups and coerces via serde_qs).
    Form,
}

thread_local! {
    // Per-thread rather than process-global: the test suite runs many tests concurrently, each on
    // its own thread, and each picks an encoding independently — a shared global would race.
    static ENCODING: Cell<Encoding> = const { Cell::new(Encoding::Json) };
}

/// Sets the form-body encoding pagesnob uses on the current thread. Defaults to [`Encoding::Json`].
pub fn set_encoding(encoding: Encoding) {
    ENCODING.with(|c| c.set(encoding));
}

/// The form-body encoding currently active on this thread.
pub fn encoding() -> Encoding {
    ENCODING.with(|c| c.get())
}
