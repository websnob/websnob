---
layout: guide
title: Templates and Layouts
description: Render pages with Tera templates, layouts and partials.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Where templates live, and how a handler renders one.
* How layouts and partials keep pages consistent.
* Which variables every template can use.
* How templates are loaded in development, in tests and in production.
</div>

* TOC
{:toc}

## Where Templates Live

Websnob renders HTML on the server with [Tera](https://keats.github.io/tera/), a template language much like Jinja. Templates live in `blog/views/`, in a folder per resource:

```
blog/views/
├── base.html
├── pagination.html
├── components/
│   └── _search_box.html
└── books/
    ├── index.html
    ├── show.html
    ├── new.html
    ├── edit.html
    └── _form.html
```

* `base.html` is the layout every page extends.
* Each resource's pages are named after the handler that renders them.
* A name starting with `_` is a partial: a piece of a page, never rendered on its own.
* `components/` holds partials shared by more than one resource.

## Rendering a Template

A handler takes the `Templates` extractor and renders a template by its path inside `views/`, with the data it needs:

```rust
pub fn show(Path(id): Path<i64>, auth: Auth<User>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;
    Ok(templates.html("books/show.html", json!({ "book": book })))
}
```

The data must serialize to a JSON object; each key becomes a variable. Models derive `Serialize`, so you can pass them straight in:

```html
{% raw %}<h1>{{ book.title }}</h1>
{% if book.published_at %}
  <p>Published {{ book.published_at | date(format="%B %Y") }}</p>
{% endif %}{% endraw %}
```

Tera escapes every value it prints, so a title containing `<script>` shows as text. Use the `safe` filter only for HTML you built yourself.

## Layouts

`base.html` holds what every page shares: the `<head>`, navigation, flash messages and footer. It leaves blocks for each page to fill:

```html
{% raw %}<!DOCTYPE html>
<html>
<head>
  <title>{% block title %}Blog{% endblock %}</title>
  <script src="/static{{ git_hash_suffix }}/websnob.js" defer></script>
</head>
<body>
  <main>
    {% for msg in flash %}
      <div role="alert" class="alert alert-{{ msg.kind }}">{{ msg.message }}</div>
    {% endfor %}
    <div id="errors" role="alert" class="alert alert-error hidden">
      <span id="errors-message"></span>
    </div>
    {% block content %}{% endblock %}
  </main>
</body>
</html>{% endraw %}
```

A page extends the layout and fills in the blocks:

```html
{% raw %}{% extends "base.html" %}

{% block title %}{{ book.title }} - Blog{% endblock %}

{% block content %}
  <h1>{{ book.title }}</h1>
{% endblock %}{% endraw %}
```

The `#errors` alert is where form errors without a field appear; see [Validations]({{ '/guides/validations.html' | relative_url }}).

The `base.html` that `websnob new` creates has one more block, `nav`, which a page uses to highlight its link in the navigation bar:

```html
{% raw %}{% block nav %}{% set_global active_nav = "books" %}{% endblock %}{% endraw %}
```

## Partials

The new and edit pages show the same form. Put it in a partial, and include it from both:

```html
{% raw %}{% extends "base.html" %}

{% block content %}
  <h1>Edit {{ book.title }}</h1>
  <form data-method="PUT" action="/books/{{ book.id }}">
    {% include "books/_form.html" %}
    <button type="submit" class="btn btn-primary">Update</button>
  </form>
{% endblock %}{% endraw %}
```

An included partial sees the same variables as the page that includes it. The new page has no `book`, so the partial checks for one before it reads it, as in `value="{% raw %}{% if book is defined %}{{ book.title }}{% endif %}{% endraw %}"`. To give it a different value under the name it expects, `set` it first:

```html
{% raw %}{% set book = featured_book %}{% include "books/_card.html" %}{% endraw %}
```

## Variables on Every Page

Some variables are available in every template without the handler passing them:

| Variable | What it holds |
|---|---|
| `app_name` | The app's `display_name`, from `APP` in `lib.rs`, like `Blog`. |
| `git_hash_suffix` | What release builds add to `/static` URLs; see [Frontend Without a Framework]({{ '/guides/frontend.html' | relative_url }}). |
| `current_user` | The signed-in user, or nothing. |
| `flash` | Flash messages to show once; see [Flash Messages and Redirects]({{ '/guides/flash-and-redirects.html' | relative_url }}). |
| `base_path` | The current page's path, like `/books`. |
| `page_query` | The current query string without `page`, for page links. |
| `language` | The page's language, for `<html lang>`. |

`current_user` comes from your app: `blog/src/templates.rs` implements `TemplateContext` for the `AppState`, which adds variables on each request. To add your own, insert them there:

```rust
impl TemplateContext for AppState {
    fn template_context(&self, parts: &Parts, context: &mut HashMap<String, Value>) {
        let current_user = parts.extensions.get::<User>();
        context.insert("current_user".into(), tera::to_value(current_user).unwrap());
    }
}
```

## Translations

Text in double square brackets is translated:

```html
{% raw %}<button type="submit">[[ Save ]]</button>{% endraw %}
```

The text is also the key, and the English. See [Translations]({{ '/guides/translations.html' | relative_url }}).

## Loading Templates

Templates load differently depending on how the application runs:

* **In development**, templates are read from `views/` on every request. Save a template and reload the page; there is nothing to recompile.
* **In tests and in production**, templates are embedded in the binary when it's compiled. Tests don't read the disk, and a deployed server needs no `views/` folder.

When a template fails to render, the response is a 500. In development, the page shows the error and the variables the template received, so you can see what was missing. In production it shows only "Internal error", and the error is reported to your monitoring service.

## No Scripts in Templates

Templates never contain `<script>` blocks. JavaScript lives in static files under `blog/static/`, loaded from the layout. See [Frontend Without a Framework]({{ '/guides/frontend.html' | relative_url }}).

## Testing Templates

You don't test templates on their own: every page a test visits is rendered by its template. Pagesnob also checks that every link and form on the page leads to a real route, so a mistyped URL in a template fails the test that renders it.

```rust
app.login("user").get(&format!("/books/{}", book.id)).await;
assert!(app.has_text(&book.title));
```
