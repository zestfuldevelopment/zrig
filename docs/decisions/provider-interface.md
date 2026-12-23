# One provider interface

## Decision

Provider names, fields and behaviour stay inside that provider's adapter crate. Elsewhere they appear only as opaque provider metadata and user-facing labels. The host drives every provider through [`zrig-provider`](../../crates/zrig-provider), where an adapter does no I/O and keeps no clock.

## Reason

The terminal and mobile clients project one event stream, normalized once, so neither has to understand a provider's output ([architecture](../architecture.md)). Without I/O in the adapter, a simulator can drive any of them deterministically. [The crate's README](../../crates/zrig-provider/README.md) compares the interface with four providers.

## Rejected

Provider-specific behaviour in the host, protocol or clients.

## Revisit when

A provider cannot be described through the interface without losing what a user needs to decide on. An adapter reports an unsupported or unknown capability rather than working around the interface.
