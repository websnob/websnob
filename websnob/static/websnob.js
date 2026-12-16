// Loading bar
const loadingBar = (() => {
  const style = document.createElement('style');
  style.textContent = `
    #loading-bar {
      position: fixed; top: 0; left: 0; height: 3px; z-index: 9999;
      background: var(--color-primary, oklch(0.6569 0.196 275.75));
      width: 0; opacity: 0; transition: none;
    }
    #loading-bar.active {
      opacity: 1;
      animation: loading-grow 8s cubic-bezier(0.1, 0.5, 0.3, 1) forwards;
    }
    #loading-bar.done {
      width: 100%; opacity: 0;
      transition: opacity 0.3s ease 0.1s;
    }
    @keyframes loading-grow {
      0% { width: 0 } 30% { width: 60% } 60% { width: 80% } 100% { width: 95% }
    }
  `;
  document.head.appendChild(style);
  const bar = document.createElement('div');
  bar.id = 'loading-bar';
  document.documentElement.appendChild(bar);

  return {
    start() {
      bar.className = '';
      void bar.offsetWidth;
      bar.className = 'active';
    },
    stop() {
      bar.className = 'done';
    },
  };
})();

// Link clicks via fetch
document.addEventListener('click', async (event) => {
  const link = event.target.closest('a');

  if (!link ||
      link.origin !== window.location.origin ||
      link.target === '_blank' ||
      link.hasAttribute('data-no-fetch') ||
      link.hasAttribute('download') ||
      _isSamePageAnchor(link) ||
      event.button !== 0 ||
      event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;

  event.preventDefault();
  loadingBar.start();
  try {
    const response = await fetch(link.href);
    if (!_isHtml(response)) {
      // JSON, a file, ...: the browser shows it as it would without websnob.js; a download leaves the page, so the bar stops.
      loadingBar.stop();
      window.location.href = link.href;
      return;
    }
    await swapPage(response, 'GET');
  } catch (err) {
    console.error('Navigation failed, falling back to standard load', err);
    window.location.href = link.href;
  }
  loadingBar.stop();
});

// A link to an anchor on the current page scrolls natively instead of refetching the page.
function _isSamePageAnchor(link) {
  return link.hash !== '' &&
    link.pathname === window.location.pathname &&
    link.search === window.location.search;
}

// Form submissions via fetch
document.addEventListener('submit', async (event) => {
  const form = event.target;
  if (!form.action) return;

  event.preventDefault();
  if (form.inert) return;
  form.inert = true;
  const method = form.dataset.method || form.method;
  const options = { method };
  let url = form.action;
  const payload = new URLSearchParams(new FormData(form, event.submitter));
  const fileError = await putFileTexts(form, payload);
  if (fileError) {
    clearErrors();
    displayErrors([fileError]);
    form.inert = false;
    return;
  }

  if (method.toUpperCase() === 'GET') {
    url = `${form.action}?${payload}`;
  } else if (method.toUpperCase() !== 'DELETE') {
    options.body = payload;
  }

  loadingBar.start();
  try {
    const response = await fetch(url, options);
    if (response.ok) {
      await swapPage(response, method);
    } else {
      clearErrors();
      displayErrors(await errorsOf(response));
      form.inert = false;
    }
  } catch (err) {
    console.error('Form submission failed', err);
    clearErrors();
    displayErrors([{ message: 'Could not reach the server. Please try again.' }]);
    form.inert = false;
  }
  loadingBar.stop();
});

// The errors of a failed response; one general error when its body is not the JSON `{errors}` (a 413, a proxy's 502 page, ...).
async function errorsOf(response) {
  try {
    const data = await response.json();
    if (Array.isArray(data.errors) && data.errors.length > 0) return data.errors;
  } catch (_) {}
  return [{ message: `Something went wrong (${response.status}). Please try again.` }];
}

// File text inputs: <input type="file" name="x" data-file-text data-max-bytes="..."> posts the
// chosen file's text as the plain field `x` ("" when no file is chosen), so the handler takes it
// like any other string - nothing in this stack reads multipart. A file over data-max-bytes is
// not submitted; its error shows in `#x-error` like a server-side field error, since the server
// would answer an oversized body with a bare 413 the form can't show.
// Mirrored by pagesnob's `attach_file`.
async function putFileTexts(form, payload) {
  for (const input of form.querySelectorAll('input[type="file"][data-file-text]')) {
    if (!input.name || input.disabled) continue;
    const file = input.files[0];
    const maxBytes = Number(input.dataset.maxBytes);
    if (file && maxBytes && file.size > maxBytes) {
      const mb = (maxBytes / (1024 * 1024)).toFixed(1);
      return { field: input.name, message: `${file.name} is too large. Choose a file of at most ${mb} MB.` };
    }
    payload.set(input.name, file ? await file.text() : '');
  }
  return null;
}

// Support Back/forward after history.pushState
window.addEventListener('popstate', async () => {
  try {
    const response = await fetch(window.location.href);
    if (!_isHtml(response)) throw new Error(`not a page: ${response.headers.get('content-type')}`);
    await swapPage(response, 'GET');
  } catch (err) {
    console.error('Back/forward failed, falling back to standard load', err);
    window.location.reload();
  }
});

function _isHtml(response) {
  return (response.headers.get('content-type') || '').startsWith('text/html');
}

// The scripts and stylesheets a page's head loads: they change with a deploy (static-<hash>) or a page's own head block.
function _headAssets(doc) {
  return [...doc.head.querySelectorAll('script[src], link[rel="stylesheet"]')]
    .map(el => el.getAttribute('src') || el.getAttribute('href'))
    .join('\n');
}

// `method` is the request's; a response to one that GET can repeat is reloaded in full when its head differs.
async function swapPage(response, method) {
  const url = response.url;
  const html = await response.text();
  const newDoc = new DOMParser().parseFromString(html, 'text/html');

  // Swapping the body alone would keep the old head, so a page that needs other scripts or styles loads in full.
  const repeatable = method.toUpperCase() === 'GET' || response.redirected;
  if (repeatable && _headAssets(newDoc) !== _headAssets(document)) {
    window.location.href = url;
    return;
  }

  document.body.replaceChildren(...newDoc.body.childNodes);
  document.title = newDoc.title;
  document.dispatchEvent(new Event("dom:load"));

  if (url !== window.location.href) {
    window.history.pushState({}, '', url);
  }
  window.scrollTo(0, 0);
  document.dispatchEvent(new Event("page:load"));
}

function clearErrors() {
  document.querySelectorAll('[id$="-error"]').forEach(el => {
    el.textContent = '';
    el.classList.add('hidden');
  });
  document.querySelectorAll('.input-error').forEach(el => {
    el.classList.remove('input-error');
  });
  const alert = document.getElementById('errors');
  if (alert) {
    document.getElementById('errors-message').textContent = '';
    alert.classList.add('hidden');
  }
}

function displayErrors(errors) {
  const general = [];

  if (!errors) { return; }

  for (const error of errors) {
    if (error.field) {
      const el = document.getElementById(`${error.field}-error`);
      if (el) {
        el.textContent = error.message;
        el.classList.remove('hidden');
        const input = document.getElementById(error.field);
        if (input) input.classList.add('input-error');
        continue;
      }
    }
    general.push(error.message);
  }

  if (general.length > 0) {
    const alert = document.getElementById('errors');
    if (alert) {
      document.getElementById('errors-message').textContent = general.join(', ');
      alert.classList.remove('hidden');
    }
  }
}

// Generic poll-after-POST: any button with data-poll gets wired up.
// POSTs to the URL, then polls {url}/{id} until the status resolves.
// Texts are configurable via data attributes; the sibling .poll-status
// span shows progress.
//
//   <button data-poll="/.../exports"
//           data-poll-start="Starting export…"
//           data-poll-progress="Generating export…"
//           data-poll-ready="Export ready ({count} items)"   <- {key} is the status response's `key`
//           data-poll-download="Download CSV"
//           data-poll-error="Export failed">Export CSV</button>
//   <span class="poll-status text-sm"></span>
//
document.addEventListener("page:load", () => {
  document.querySelectorAll("[data-poll]").forEach((button) => {
    const baseUrl = button.dataset.poll;
    const status = button.parentElement.querySelector(".poll-status");
    if (!status) return;

    const startText = button.dataset.pollStart || "Starting…";
    const progressText = button.dataset.pollProgress || "Processing…";
    const readyText = button.dataset.pollReady || "Ready";
    const downloadText = button.dataset.pollDownload || "Download";
    const errorPrefix = button.dataset.pollError || "Failed";

    function fail(message) {
      status.textContent = message ? `${errorPrefix}: ${message}` : `${errorPrefix}.`;
      button.disabled = false;
    }

    function ready(id, data) {
      const link = document.createElement("a");
      link.className = "link";
      link.href = `${baseUrl}/${id}/download`;
      link.setAttribute("data-no-fetch", "");
      link.setAttribute("download", "");
      link.textContent = downloadText;
      status.replaceChildren(`${fillPlaceholders(readyText, data)} — `, link);
      button.disabled = false;
    }

    function poll(id) {
      // Stop once the page has moved on and the button is gone.
      if (!button.isConnected) return;
      fetchJson(`${baseUrl}/${id}`)
        .then((data) => {
          if (data.status === "pending" || data.status === "processing") {
            status.textContent = progressText;
            setTimeout(() => poll(id), 2000);
          } else if (data.status === "ready") {
            ready(id, data);
          } else {
            fail(data.error);
          }
        })
        .catch(() => fail());
    }

    button.addEventListener("click", () => {
      button.disabled = true;
      status.textContent = startText;

      fetchJson(baseUrl + "?" + new URLSearchParams(window.location.search).toString(), {
        method: "POST",
      })
        .then((data) => {
          if (data.id === undefined || data.id === null) throw new Error("no id");
          poll(data.id);
        })
        .catch(() => fail());
    });
  });
});

// The JSON body of a successful response; rejects on a network error or an error status.
async function fetchJson(url, options) {
  const response = await fetch(url, options);
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  return response.json();
}

// Replaces each {key} in text with data[key], leaving unknown keys as they are.
function fillPlaceholders(text, data) {
  return text.replace(/\{(\w+)\}/g, (match, key) => (key in data ? String(data[key]) : match));
}

window.addEventListener('load', function () {
  document.dispatchEvent(new Event("page:load"));
});

window.addEventListener('DOMContentLoaded', function () {
  document.dispatchEvent(new Event("dom:load"));
});

