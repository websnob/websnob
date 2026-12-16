---
layout: guide
title: Translations
description: Translate pages and messages with a TOML file keyed by the English text.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How to mark text for translation in a template.
* Where translations live, and how they're written.
* How to choose a page's language.
* How to translate text in Rust.
</div>

* TOC
{:toc}

## Marking Text

Put text that should be translated in double square brackets:

```html
{% raw %}<h1>[[ Your books ]]</h1>
<button type="submit">[[ Log in ]]</button>{% endraw %}
```

The text is the key, and also the English. A page in a language without a translation for it shows the English, so a missing translation never breaks a page.

## Writing Translations

Translations live in TOML files in `blog/translations/`, with one entry per key and a line per language:

```toml
["Log in"]
nb = "Logg inn"
de = "Anmelden"

["Your books"]
nb = "Dine bøker"
de = "Deine Bücher"
```

For long texts, or text used in code, use a short key and give the English with `en`:

```toml
["book.status.overdue"]
en = "Overdue"
nb = "Forfalt"
```

Every `.toml` file in the folder is read, so you can split translations by area. In development, changes show on the next page load; release builds embed the files.

## Choosing the Language

Every page has a `language` variable, `"en"` unless your app sets it. Set it in `template_context`, in `blog/src/templates.rs`, where the app adds its own variables (see [Templates and Layouts]({{ '/guides/templates.html' | relative_url }})), from wherever your app keeps it: the user's settings, a cookie, or a fixed value for an app with one audience:

```rust
impl TemplateContext for AppState {
    fn template_context(&self, parts: &Parts, context: &mut HashMap<String, Value>) {
        let current_user = parts.extensions.get::<User>();
        let language = current_user.map_or("en", |user| user.language.as_str());
        context.insert("language".into(), language.into());
        context.insert("current_user".into(), tera::to_value(current_user).unwrap());
    }
}
```

Without it, pages are in English.

## Text With Values

`[[ … ]]` is short for a lookup in `t`, the current language's translations, with the English as the default:

```html
{% raw %}{{ t["Your books"] | default(value="Your books") }}{% endraw %}
```

Write it out like this when you need a filter after it, such as filling in a placeholder:

```toml
["{count} books on loan"]
nb = "{count} bøker utlånt"
```

```html
{% raw %}{{ t["{count} books on loan"] | default(value="{count} books on loan") | replace(from="{count}", to=count) }}{% endraw %}
```

Keep the whole sentence in one key, so translators can put the value where their language needs it.

## In Rust

Text built in a handler or service, like the labels of a form's options, is translated with `translate`:

```rust
pub fn show(State(t): State<Arc<Translations>>, ...) -> Result<impl IntoResponse, AppError> {
    let label = t.translate(&user.language, "book.status.overdue");
    ...
}
```

`translate` falls back to English, then to the key itself, so it never fails. The translations come from the templates, and the `AppState` that `websnob new` creates has the `FromRef` that lets a handler take them as `State<Arc<Translations>>`.

A flash message is text built in Rust too, so translate it the same way: `redirect_with_flash(jar, "/books", t.translate(&auth.language, "Book created."))`.

## Testing Translations

A missing translation falls back to English rather than failing, so tests don't notice one. To test a language, set it the way your app does, then check the text:

```rust
app.login("norwegian-user").get("/books").await;
assert!(app.has_text("Dine bøker"));
```
