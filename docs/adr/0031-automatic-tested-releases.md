# ADR 0031: Automatic tested patch releases

Status: Accepted

Main CI is the sole publisher. Manual dispatch and the daily recovery schedule
resume that same pipeline; neither opts into an alternative publisher. PRs run
the complete validation graph without release writes.

Version selection and immutable tagging use the shared actions pinned in
`ci.yml`. Publication versions contain exactly three numeric components:
`major.minor.patch`. Both the read-only plan and release preparation select
`release-bump: patch`. Every automatically selected publication increments the
patch component, including releases containing features or breaking changes.
Scoped Conventional Commits and accurate breaking-change footers are mandatory;
they describe the change without selecting a minor or major publication.
The planner rejects invalid unreleased headers. Minor and major changes require
an explicit version decision and the release approval gate.

Cargo and Python declare the same stable version. New publications do not use
alpha, beta, release-candidate, development, or local-version suffixes. Immutable
tags and archives retain their original identities, including historical PEP 440
tags such as `v0.2.0a1`. Retrying an interrupted publication restores its exact
tested version and archives rather than allocating another patch. Documentation
deployments that publish no package do not consume package versions. There is
one shared release planner and one tested publication pipeline.

The repository-scoped release-writer App records GitHub-verified version commits
with an expected-head guard. `cargo version-info` invokes the declared companion
hook to synchronize `pyproject.toml` and `uv.lock`. Every downstream checkout
uses the returned revision, including the step exposing the Python version.
The shared tagger verifies that revision's Cargo manifest. Cargo is not a
separately published crate.

All four stable-ABI platform wheels and 20 installed platform/interpreter suites
(ADR 0077), source-archive tests, native coverage, exact-term
storage contracts and lint gates remain mandatory. Publication consumes the
original tested artifacts and retains the immutable archive bundle and hashes
in a draft GitHub release. Recovery finishes an incomplete tag before advancing
to another version and restores the original bundle rather than replacing it
with newly built bytes. Only missing PyPI files are uploaded; unexpected files,
hash differences and service/authentication failures are hard errors. Only a
404 can mean an absent GitHub release. Finalize the draft after registry hash
verification succeeds.

A release writes its version commit to main, and that push starts one more run.
When that run starts, the release is normally out. `scripts/published_release.py`
then skips the build, test, coverage and documentation jobs, because the release
itself passed them for this commit. It does so only if there is nothing to
release, the version tag names this commit, its message is that of a version
commit, the GitHub release is not a draft, and PyPI has exactly the files of that
version. A missing or unexpected answer means that everything runs. The final
`test` job accepts a skipped job only when `prepare` reports this case; a job
that fails, is cancelled or is skipped for another reason fails the run. Pull
requests, manual dispatches and the daily schedule always run everything.

Shared engine source fingerprints remain the compatibility contract between
companion wheels. Automatic publication makes updated rdflib-turbo engines
available after successful main CI; it does not imply that independently
released companion versions share a numeric version or that every latest
registry combination is compatible.
