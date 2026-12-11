The strongest findings are unbounded event queuing, indefinitely retained requests, and reconnect paths that can orphan reader threads and sockets. **The reported 85 MB RSS is about 25 MB above budget, but static inspection cannot attribute that excess to a specific leak.**

No files were written, builds run, or tests executed. Findings cover the working tree, including edits occurring during inspection. “Confirmed” means the code path is traced; memory and CPU savings remain unmeasured.

1. **P1 | Confirmed | Unbounded event tasks, including while the panel is closed.**  
   [AppStore.swift:131](macos/Sources/RunDev/Store/AppStore.swift:131), lines 148-159.  
   **Mechanism:** Every service/deploy log is subscribed regardless of visibility. Every incoming message creates a separate main-actor task retaining its decoded payload. The 500-entry limit applies only after execution; it does not bound queued messages. Sustained output can therefore grow memory when producers outrun the main actor. Each applied log also updates `lastPoll` and shifts the retained array with `removeFirst`.  
   **Fix:** Subscribe to logs only when needed, recovering recent history with `get_logs`. Use one bounded, ordered event consumer; batch log updates and use a ring buffer. Preserve state transitions, and recover from overflow with a snapshot rather than silently dropping arbitrary events.

2. **P1 | Confirmed | Pending requests retain suspended callers indefinitely.**  
   [DaemonConnection.swift:92](macos/Sources/RunDevCore/DaemonConnection.swift:92), lines 137-142 and 166-169.  
   **Mechanism:** `pending` has no deadline, cancellation handler, or maximum size. A daemon that stays connected without answering retains continuations and their suspended task state. A malformed reply is silently discarded before its request is removed. UI actions consequently remain retained and their `InFlightActions` IDs remain occupied.  
   **Fix:** Add operation-appropriate deadlines, cancellation cleanup, and a pending-request limit. Remove and resume each continuation exactly once. Fail malformed correlated replies explicitly; drain pending requests during connection teardown.

3. **P1 | Confirmed, conditional on disconnect during initialization | Concurrent reconnect loops can orphan connections.**  
   [AppStore.swift:99](macos/Sources/RunDev/Store/AppStore.swift:99), lines 119-145 and 173-175; [DaemonConnection.swift:68](macos/Sources/RunDevCore/DaemonConnection.swift:68).  
   **Mechanism:** If the connection closes while the original `start()` awaits resource/log requests, `connectionClosed` starts another `start()`. The original swallows request failures, returns from `followLogs`, and loops again. Both attempts can suspend in the retry loop, then assign successful connections without checking ownership again. The overwritten connection is never closed. Its reader retains `self` for the entire blocking `readLoop`, despite the weak capture.  
   **Fix:** Give one stored task exclusive ownership of connection/reconnect work. Check cancellation and attempt identity before installation; explicitly close losing connections. Disconnect callbacks should notify that owner, not launch another loop.

4. **P1 | Confirmed race | Old readers can tear down newer socket attempts.**  
   [DaemonConnection.swift:60](macos/Sources/RunDevCore/DaemonConnection.swift:60), lines 82-88 and 137-164.  
   **Mechanism:** The same connection object is reused across handshake retries without waiting for its previous reader to exit. Old-reader cleanup unconditionally drains the current `pending` dictionary, signals the current handshake semaphore, and invokes the current close callback. Comparing integer descriptors does not identify a connection generation: descriptor reuse can also make an old reader close or read the new socket.  
   **Fix:** Isolate state per connection attempt. Shut down the old socket, await reader completion, and close its descriptor exactly once before reuse. Associate messages, callbacks, pending requests, and handshake state with that attempt.

5. **P2 | Confirmed | Blocking socket operations stall progress.**  
   [AppStore.swift:166](macos/Sources/RunDev/Store/AppStore.swift:166); [DaemonConnection.swift:73](macos/Sources/RunDevCore/DaemonConnection.swift:73), lines 107-120.  
   **Mechanism:** The main-actor connection helper calls synchronous `connect`, including a semaphore wait of up to three seconds per handshake. Separately, `send` holds the shared state lock during blocking writes. If the daemon stops consuming, reply handling and `close()` cannot acquire that lock.  
   **Fix:** Run transport operations outside the main actor. Use bounded/nonblocking writes on a serialized transport executor; never hold the state lock across blocking I/O. Make shutdown capable of interrupting stalled operations.

6. **P2 | Suspected | Reader-thread autorelease accumulation.**  
   [DaemonConnection.swift:124](macos/Sources/RunDevCore/DaemonConnection.swift:124), lines 154-166.  
   **Mechanism:** The long-lived `Thread` repeatedly invokes Foundation JSON APIs without an explicit, periodically drained `autoreleasepool`. Temporary Objective-C objects could survive across many messages. Whether these APIs actually accumulate enough autoreleased objects on the deployed runtime is unverified.  
   **Fix:** Wrap each decoded frame, or bounded batch, in `autoreleasepool`. Keep only the resulting Swift message beyond that scope. This is a plausible RSS-growth mechanism, not a confirmed explanation for the 85 MB measurement.

7. **P2 | Confirmed | Expensive framing and duplicate JSON parsing; no incoming frame limit.**  
   [DaemonConnection.swift:130](macos/Sources/RunDevCore/DaemonConnection.swift:130), lines 154-166.  
   **Mechanism:** Every newline reconstructs the remaining buffer with `Data(...)`; an incomplete frame is rescanned from the beginning after every read. Every complete message is parsed into a Foundation object graph and then decoded again with a newly constructed `JSONDecoder`. A missing newline allows the receive buffer to grow without limit.  
   **Fix:** Track a consumption/search offset and compact once per batch. Enforce a documented incoming-frame limit compatible with snapshots and log replies. Decode envelope metadata and payload through one decoder pass, preserving the incompatible-hello rejection behavior.

8. **P2 | Confirmed | Resource updates cause quadratic searches and broad UI invalidation.**  
   [AppStore.swift:255](macos/Sources/RunDev/Store/AppStore.swift:255); [PanelQueries.swift:27](macos/Sources/RunDev/Store/PanelQueries.swift:27); [RunDevApp.swift:36](macos/Sources/RunDev/RunDevApp.swift:36).  
   **Mechanism:** Each resource figure searches every project's service array, approaching O(S²). Both metrics are written even when unchanged. Because metrics live inside observable `projects`, status summaries, lists, and the menu-bar attention calculation share the same invalidation source. The current `groupedServices` implementation additionally flattens and filters all services once per displayed project.  
   **Fix:** Index services by ID and skip unchanged metrics. Separate rapidly changing resource values from project configuration/status. Build grouped rows and project counts in one pass; keep menu-bar alert state independent of resource changes.

9. **P2 | Confirmed wiring/churn; closed-panel CPU suspected | Visibility does not control all background UI work.**  
   [RunDevApp.swift:30](macos/Sources/RunDev/RunDevApp.swift:30); [PulseDot.swift:16](macos/Vendor/mac-kit/Sources/Kit/PulseDot.swift:16), line 31; [StarOffer.swift:52](macos/Vendor/mac-kit/Sources/Kit/StarOffer.swift:52).  
   **Mechanism:** `trackPanelVisibility()` has no app call site, so `StarOffer` sees the default `panelVisible = true`. `PulseDot` ignores visibility and reduced motion altogether; each representable update destroys and recreates its layers and infinite animation. Resource subscription uses view appearance callbacks, which do not express window occlusion. Actual animation CPU after closing the panel depends on framework behavior.  
   **Fix:** Drive subscriptions and kit visibility from actual window visibility/occlusion. Serialize subscription reconciliation to the latest desired state. Keep pulse layers persistent and start/stop animations only when necessary. Pause the relative-time timeline while hidden.

10. **P2 | Confirmed | Repeated Update presses launch overlapping work.**  
    [AboutModel.swift:111](macos/Sources/RunDev/Store/AboutModel.swift:111), lines 126-140.  
    **Mechanism:** Each press starts another untracked task. There is no installing flag or shared in-flight guard, so presses from the panel/About view can overlap downloads and installer processes. Downloads are file-backed, so this is not evidence that entire archives occupy app RAM.  
    **Fix:** Maintain one update task and observable installation state. Reject subsequent starts until download and installer completion, and clean temporary directories on failure.

11. **P3 | Confirmed | Removed sources and expired deploy state accumulate.**  
    [AppStore.swift:136](macos/Sources/RunDev/Store/AppStore.swift:136), line 239; [AppStoreActions.swift:49](macos/Sources/RunDev/Store/AppStoreActions.swift:49), lines 71-75.  
    **Mechanism:** `followedLogs` only gains entries until disconnection; removed projects/services are never unsubscribed. Expired deploy tokens/titles are ignored during display but remain stored, including for deleted projects. Growth follows distinct names encountered during a long session.  
    **Fix:** Reconcile added and removed log sources after snapshots/project changes. Purge deleted-project entries and expired tokens opportunistically; no polling timer is needed.

12. **P3 | Confirmed | A new formatter is allocated for every log timestamp render.**  
    [SheetFields.swift:150](macos/Sources/RunDev/Store/SheetFields.swift:150).  
    **Mechanism:** `LogRow.body` calls `Format.time`, which creates and configures a `DateFormatter` each time. Log turnover repeatedly pays this setup cost on the main actor.  
    **Fix:** Reuse one main-actor formatter, updating it when locale/time-zone settings change, or use a reusable `Date.FormatStyle`.

13. **P3 | Confirmed extra view structure; performance magnitude unmeasured | Render probes remain in production UI.**  
    [Probe.swift:23](macos/Sources/RunDev/Store/Probe.swift:23), lines 34-40.  
    **Mechanism:** Every tagged control/text installs a `GeometryReader` background and preference-producing closure, including ordinary app operation. This enlarges the view graph; preference aggregation cost depends on whether a consumer is present.  
    **Fix:** Enable probes only in render/replay mode. In ordinary operation, return the original content without geometry/preference nodes.

14. **P3 | Confirmed | Settings rendering performs synchronous filesystem work.**  
    [SettingsModel.swift:37](macos/Sources/RunDev/Store/SettingsModel.swift:37), lines 42-49 and 98-105; [Panes.swift:114](macos/Sources/RunDev/Views/Settings/Panes.swift:114).  
    **Mechanism:** Cloak rows walk each service's ancestor directories from `body`; the setting getter reads/parses YAML synchronously. Project resource mutations can invalidate the pane even though these values have not changed.  
    **Fix:** Load these values asynchronously on pane entry and relevant configuration changes. Render cached results; invalidate them when service paths or configuration change.

15. **P3 | Confirmed kit defect; currently unused by RunDev | Detached Markdown jobs outlive cancellation.**  
    [LongText.swift:31](macos/Vendor/mac-kit/Sources/Kit/LongText.swift:31).  
    **Mechanism:** Cancelling `.task(id:)` does not cancel its detached parser. Rapid text/expansion changes can leave several parsers retaining different source strings and doing obsolete work. The cancellation check only prevents publishing their results. No RunDev call site was found, so this does not explain current app RSS.  
    **Fix:** Propagate cancellation to the parser task, add cooperative checks, and serialize/coalesce preparation when the supplied parser cannot be interrupted.

The closure sweep found no demonstrated conventional retain cycle in the notification observers or installer termination handler: both use weak captures, and window observers have removal paths. The paste monitor has disappearance cleanup and no RunDev call site. There are no `Timer`, `DispatchSource`, or `FileHandle.readabilityHandler` instances in the audited runtime sources. The 15-minute update loop deliberately retains the app store for app lifetime; that alone is not a leak, although its task should have cancellation-aware shutdown.

The retained log array is bounded; there is no growing resource-history array. Vendor image caching has two supported keys, and the mesh image is a singleton. These do not support an unbounded-cache diagnosis. Agencil’s second opinion was used to challenge the lifecycle findings; the final conclusions above were checked against the code.

**Top five fixes, ranked by expected memory/CPU gain** — estimates, not measured savings:

1. **Gate log subscriptions and bound/batch event delivery (#1).** Highest expected ongoing gain when services produce output, including with the panel closed.
2. **Fix connection ownership and request completion (#2-4).** Highest protection against retained tasks, orphan threads/sockets, and repeated recovery work.
3. **Simplify decoding/framing and add bounded autorelease scopes (#6-7).** Reduces per-message allocation/CPU; potentially substantial RSS benefit if autorelease accumulation is verified.
4. **Separate resource metrics and replace repeated searches/grouping (#8).** Highest expected improvement as service/project counts grow.
5. **Connect real visibility and reuse animation layers (#9).** Reduces animation churn and makes hidden-panel behavior explicit; closed-panel savings remain unverified.