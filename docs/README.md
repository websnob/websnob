# Websnob website

The official Websnob website. GitHub Pages builds it with Jekyll on push, so there is no build step of our own.

## Writing guides

1. Add `guides/<name>.md` with front matter `layout: guide`, `title` and `description`.
2. List it in `_data/guides.yml` so it shows in the sidebar and on the guides index.

## Preview locally

    cd docs
    bundle install
    bundle exec jekyll serve

Then open http://localhost:4000/websnob/.

## Publish

In the repo's Settings → Pages, deploy from the `main` branch, `/docs` folder. `baseurl` in `_config.yml` must match the repo name (`/websnob`).
