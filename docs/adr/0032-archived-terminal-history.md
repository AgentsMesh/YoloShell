# ADR 0032: Archived terminal history

## Status

Accepted, 2026-11-02. Extended on 2026-11-28 to support finished, unarchived runtimes.

## Context

Archiving a terminal already retains its durable session directory: the
manifest is marked `archived`, the Worker has settled, and the output journal
and last snapshot remain on disk. The public `list` command can include archived
rows, but there was no read path for their retained output. The Web client could
archive finished sessions yet their history disappeared from every surface.

The live test machine accumulated 191 archived and 62 finished sessions. A
history view must read one exact archived runtime without reviving a Worker,
without exposing the Host filesystem, and without loading an unbounded journal
into the Hub or browser.

## Decision

### Public contract

Add an additive, rights-gated public method:

```text
read_terminal_history {
  request: {
    schema_version: 1,
    target: { address: { hub_id, terminal_id }, runtime_epoch },
    max_bytes?: u32
  }
}
```

Access is `TerminalRead` and the mutation class is `ReadOnly`. The reply is one
bounded record:

```text
terminal_history {
  target, data, from_sequence, next_sequence, truncated
}
```

`data` is standard base64 of the retained raw terminal output stream. The
default budget is 2 MiB and the maximum is 4 MiB. The recipient replays the
stream into its terminal emulator. An archived or provably finished runtime
can be read directly. A live terminal serves history through the `attach` seed.

### Host boundary

`read_terminal_history` is served by a `HistoryDispatcher` inside client-access
authorization, beside the provider projection. It delegates every unrelated
command. The Hub calls the Host over a new `read_retained_history` wire method;
the Hub never reads Worker state directly.

Authenticated peer-origin calls bypass the public client-access chain. The
federation therefore dispatches them through a `yolo_hub_dispatch::
OriginDecorator` that wraps the local backend with the same History and
Provider decorators, rebuilt for every configuration generation. A peer origin
thus serves `read_terminal_history` and `list_providers` under the peer
grant's rights, while local topology disclosure remains backend-only.

The Host holds the same session lock as Resume while reading. It verifies the
manifest, requested epoch and runtime record. An unarchived runtime must have
both recorded processes proven gone, or an exact natural exit, a verified end
of that child, and committed output through the recorded final sequence. The Host verifies the runtime again before reply.

The journal reader opens the published prefix read-only and verifies record
checksums and file identity. It leaves uncommitted bytes and cursor recovery
to the journal writer. A compacted journal can serve the retained snapshot followed by committed
output after its barrier.

### Web surface

The Web **History** view pages finished and archived terminals from the selected
machine or across reachable machines. Clients receive opaque machine handles
and a continuation for the next page. Selecting a finished row reads output
with `TerminalRead`. Archiving is a separate `Lifecycle` action.

Older Hubs without `read_terminal_history` are excluded from the list with an
explicit unavailable note. They keep their live catalogue and lifecycle
compatibility; archive history is an additive capability, not a fallback.

## Consequences

- Archive history is recoverable without reviving a Worker or changing custody.
- Compaction and byte budgets are visible as `truncated`; the client does not
  imply a complete transcript when the retained range is partial.
- The list can be paged independently of the byte budget for one output read.
- An archived session whose journal was removed by external cleanup returns
  `not_found`; a session whose runtime evidence is unsettled cannot be archived
  at all.
- The method is additive and capability-discovered, so an old peer remains
  usable with its existing public methods.
