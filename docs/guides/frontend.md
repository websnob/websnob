---
layout: guide
title: Frontend Without a Framework
description: How websnob.js handles navigation, and where your own JavaScript goes.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* What Websnob's own JavaScript does for every page.
* How to add JavaScript of your own, and when it runs.
* How static files are served and cached.
* What tests can and can't see.
</div>

* TOC
{:toc}

## What websnob.js Does

Every page loads `websnob.js`, the only JavaScript Websnob ships for every app. It makes a server-rendered app feel quick:

* **Links** to your own site are fetched in the background. When the new page arrives, its `<body>` replaces the current one, and the URL and title are updated. The `<head>` stays, so styles and scripts aren't loaded again. When the new page's `<head>` loads other scripts or stylesheets, as after a deploy or on a page with a head block of its own, it is loaded in full instead. A link that answers with something other than HTML, like JSON or a file, is left to the browser.
* **Forms** are submitted the same way. A redirect loads the next page; a 422 shows the errors in the form. See [Forms]({{ '/guides/forms.html' | relative_url }}).
* **Back and forward** work as usual: Websnob fetches the page for the URL and swaps it in.
* **A loading bar** appears at the top of the page while a request is in flight.

If a fetch fails, Websnob falls back to a normal page load.

## Opting Out

Websnob leaves a link alone, and lets the browser handle it, when:

* it goes to another site,
* it has `target="_blank"`,
* the user holds Cmd, Ctrl, Shift or Alt, to open it in a new tab or window, or to download it,
* it has the `data-no-fetch` attribute.

Use `data-no-fetch` for downloads and anything else that isn't an HTML page:

```html
<a href="/books/export.csv" data-no-fetch download>Download CSV</a>
```

## Your Own JavaScript

Put it in a file in `blog/static/`, and load it from the layout's `<head>` with `defer`, after `websnob.js`:

```html
{% raw %}<script src="/static{{ git_hash_suffix }}/blog.js" defer></script>{% endraw %}
```

`git_hash_suffix` lets browsers cache the file for a year; see [Caching](#caching) below.

Never put a `<script>` block in a template. A file can be cached, and reviewed in one place.

Because only the `<body>` is swapped, your script runs once, not on every page. Set up each page in a `page:load` listener, which runs after the first load and after every swap:

```js
// Counts the characters in every textarea with data-max-length.
document.addEventListener("page:load", () => {
  document.querySelectorAll("textarea[data-max-length]").forEach((textarea) => {
    const counter = textarea.parentElement.querySelector(".counter");
    const update = () => { counter.textContent = `${textarea.value.length} / ${textarea.dataset.maxLength}`; };
    textarea.addEventListener("input", update);
    update();
  });
});
```

Don't use `DOMContentLoaded`: it fires only on the first page. `websnob.js` also fires `dom:load` on every page, a little earlier: on the first page as soon as the HTML is parsed, rather than after images have loaded, and after a swap before the URL changes.

Find elements by `data-` attributes, and configure behavior with them, so a template turns a behavior on with markup alone:

```html
<textarea name="summary" data-max-length="500"></textarea>
<span class="counter"></span>
```

To pass data from the server to a script, put it in a `data-` attribute, as JSON if it's structured:

```html
{% raw %}<div id="map" data-shapes="{{ shapes | json_encode }}"></div>{% endraw %}
```

Keep each behavior small and self-contained: an island of interactivity on an otherwise server-rendered page.

## Built-in Behaviors

Besides navigation and forms, `websnob.js` has a few behaviors you turn on with attributes:

* **`data-poll`** on a button starts a long-running job, like an export, then polls until it's ready and shows a download link.
* **`data-file-text`** on a file input sends the chosen file's text as an ordinary form field.

File uploads to cloud storage have a script of their own, `websnob-upload.js`; see [File Uploads and Storage]({{ '/guides/file-uploads.html' | relative_url }}).

## Static Files

Files in `blog/static/` are served at `/static/`. Websnob's own files, like `websnob.js`, are served from the same path, so `/static/websnob.js` works without copying it into your app. A file of yours with the same name takes precedence.

Libraries go in `blog/static/vendor/`, as files, not from a CDN. `websnob new` puts Tailwind CSS and DaisyUI there. There's nothing to install and nothing to build.

### Caching

In a release build, every template gets a `git_hash_suffix` variable, like `-3f2a9c1`. Use it in static URLs:

```html
{% raw %}<script src="/static{{ git_hash_suffix }}/blog.js" defer></script>{% endraw %}
```

Each deploy then serves its files under a new path, like `/static-3f2a9c1/blog.js`, and browsers are told to keep them for a year without asking again. The next deploy's files have a new path, so users still get them straight away. In development the suffix is empty.

## Testing

Pagesnob, the test browser, follows the same rules as `websnob.js`: it follows links and redirects, submits forms and reads errors the same way. The two are kept in step, so tests see what users see.

Pagesnob doesn't run your own JavaScript. Keep anything that matters, like validation, permissions and calculations, on the server where tests can reach it, and let your scripts only make the page nicer to use.
