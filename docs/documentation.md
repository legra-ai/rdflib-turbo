# Documentation website

The public [rdflib-turbo documentation](https://legra-ai.github.io/rdflib-turbo/)
is rendered by GraphArch and published to GitHub Pages by `documentation.yml`.
Pull requests build a downloadable preview without deploying. Main-branch docs
publish independently of package compilation and wheel acceptance. A successful
package CI run triggers a separate refresh of the measured coverage snapshot.

## Content and navigation

The README remains the source for performance, installation, compatibility,
graph APIs, transactions, companion integration and development. Keep measurements
dated, versioned and linked to their original evidence. Documentation rendering
does not turn historical measurements into current-release claims.

`scripts/docs_source.py` extracts those sections into separate pages and attaches
stable logical identities, routes and navigation order. It also renders public
technical notes, benchmark writeups and every architecture decision under
Reference and Architecture decisions. Original repository-relative evidence
links resolve to GitHub source files. Only these explicit public directories are
collected; private plans and parity evidence are excluded.

The source assembly retains the real `pyproject.toml` and license files, so
GraphArch discovers a software project and selects the same repository
presentation as the other companion open-source repositories, including
dotenvage. Its Documentation/Repository tabs, sidebar, footer and repository
reference pages come from GraphArch; there is no separate stylesheet or generic
documentation profile to maintain. Add new top-level guide sections to the
explicit section list in `scripts/docs_source.py`.
New public Markdown notes in `docs/`, `docs/benchmarks/` or `docs/adr/` join the
corresponding reference navigation. Give each note one level-one title.

## Build locally

Use the verified GraphArch release selected by the full commit in `ci.yml`.
The GraphArch action verifies its release archive and source provenance; its
commit and version comments in the documentation and package-check workflows can
be upgraded together by Dependabot.

From the repository root, choose fresh output directories:

```sh
uv run --no-project python scripts/docs_source.py --output build/docs-source
grapharch build --offline --strict build/docs-source --output build/docs
uv run --no-project python -m http.server 8770 --directory build/docs/site
```

GraphArch validates local routes and heading links during rendering. Review the
home page, Performance tables, long reference pages and mobile navigation before
publishing. CI retains the website and documentation knowledge graph as separate
artifacts.

## Coverage URLs

`scripts/coverage_snapshot.py` selects the latest successful main-branch package
CI run, excluding PRs, failed runs and comparison-only dispatches. The workflow
downloads its original measured coverage artifact, verifies the source commit is
an ancestor of the checked-out main, and preserves its measurement date and
revision. It never relabels historical counters as a new measurement. If that
verified snapshot is unavailable, deployment fails without replacing the live site.

`scripts/documentation_site.py` assembles one Pages artifact from the validated
documentation and that measured snapshot. Documentation owns the root landing page; the coverage
landing page is at `coverage/`. Existing root badge JSON/SVG endpoints and
`reports/` paths retain their measured contents and URLs. Documentation output
cannot overwrite these reserved paths. Failed builds do not deploy a partial site.
The documentation workflow is the sole Pages publisher; its upload and deploy
jobs remain separate so a deployment retry does not create duplicate artifacts.
