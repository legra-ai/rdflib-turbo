# ADR 0087: Bind engine identity to the resolved SDK

Status: Accepted

## Context

The engine consumes published model and reasoning crates through compatible
requirements. The manifest records the minimum admitted version; Cargo.lock
records the actual SDK versions and registry checksums. Hashing only the engine
manifest and Rust sources cannot distinguish two resolved SDKs admitted by the
same requirement. The seven semantic fork identities remain necessary too.

## Decision

Engine fingerprint format 2 binds the provider-owned workspace Cargo.lock before
the existing manifest, complete engine source inventory and semantic-fork fields.
The prefix is the byte 2, `owned-workspace-lock`, a zero byte, normalized lock
bytes and another zero byte. Normalize CRLF consistently with all existing source
fields. Include the format marker in revision.rs so independently implemented
source verifiers select the explicit format. Unknown or ambiguous formats fail.

The native comparison verifier and the facade's published-source verifier derive
the same framing independently. Original published engines without a format marker
retain their established format-1 decoder and independent vectors. This is an
explicit historical input format, never a retry or substitute source authority.

The lock is the original provider workspace lock, not a consumer project's lock.
Build and verify the owned engine with that lock. Every SDK update requires fresh
artifacts and source-derived identity verification. Hashing the full workspace lock
is deliberately conservative: even a version-only workspace change produces a
new identity. No published artifact, source inventory, coverage gate or semantic
fork is exempted from verification.
