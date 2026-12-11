The P1 fixes substantially improve the app, but are not complete. Two transport hazards remain, and the new log UI adds avoidable work during sustained output. No P0 finding or demonstrated conventional retain cycle was found.

Audited clean HEAD `84076c6`, including commit `b615974` and the earlier report. No files were edited; no builds, tests, or app execution occurred. **Confirmed** means source-established; CPU and memory gains are unmeasured. Agencil refused the second opinion with “file outside the caller’s repo”; no workaround was attempted.

1. **P1 | Confirmed race | Socket descriptors can be reused before old I/O finishes.**  
   [DaemonConnection.swift:95](macos/Sources/RunDevCore/DaemonConnection.swift:95), also lines 135-141 and 149-176.  
   **Mechanism:** `close()` shuts down and immediately closes the descriptor. An old reader processing a previously read chunk can subsequently call `read(socket)` again. A writer can capture that descriptor before waiting for `writeLock`. If another connection receives the same descriptor number, old I/O can operate on the new socket. Separate `DaemonConnection` instances prevent shared-state teardown, but not descriptor reuse.  
   **Fix:** Mark the connection closing and shut down the socket, then defer its final close until all reader/writer operations finish. Serialize descriptor acquisition with transport lifetime; reject queued writes after closing.

2. **P1 | Confirmed under socket backpressure | Request deadlines do not bound blocking writes.**  
   [DaemonConnection.swift:112](macos/Sources/RunDevCore/DaemonConnection.swift:112), lines 118-120 and 137-144.  
   **Mechanism:** The continuation-registration closure synchronously calls `send()`. If `Darwin.write` blocks, the timeout can remove and resume the continuation, but cannot make that synchronous closure return. Subsequent requests can also block on `writeLock`, retaining tasks and request buffers. The separate lock protects reply processing and shutdown, but does not make writes bounded.  
   **Fix:** Use a bounded, serialized nonblocking write queue with deadlines and cancellation. A write deadline must interrupt transport I/O. Bound pending requests as well as incoming events.

3. **P2 | Confirmed | Cancellation can precede request registration and miss cleanup.**  
   [DaemonConnection.swift:117](macos/Sources/RunDevCore/DaemonConnection.swift:117).  
   **Mechanism:** `onCancel` calls `finish()` before `pending[req]` necessarily exists. Cancellation immediately before registration therefore removes nothing; the operation subsequently registers and sends the request anyway. Ordinarily it remains until reply or the 30-second timeout, rather than cancelling promptly.  
   **Fix:** Coordinate registration and cancellation through one locked request-state object. Record cancellation even before the continuation arrives; do not send an already-cancelled request.

4. **P2 | Confirmed race | A connection can close before AppStore installs it.**  
   [AppStore.swift:120](macos/Sources/RunDev/Store/AppStore.swift:120), lines 136-143 and 175-187.  
   **Mechanism:** The reader can receive hello and then EOF before `connection = link` executes. Its close callback sees no matching installed connection and is discarded. `start()` can then install the dead link and exit because `connection != nil`. Subscription failures are swallowed.  
   **Fix:** Track the connecting attempt before starting transport callbacks, and serialize successful installation with close-state handling. Discard and close attempts that have already ended. Tag inbox messages by connection generation too.

5. **P2 | Confirmed | Log work continues after closing, and subscription transitions lack reconciliation.**  
   [AppStore.swift:148](macos/Sources/RunDev/Store/AppStore.swift:148), [AppStore.swift:367](macos/Sources/RunDev/Store/AppStore.swift:367).  
   **Mechanism:** `followLogs()` checks `panelOpen` only before its first suspension. Once started, it requests every remaining source’s history and appends replies even after closing or reconnecting. Closing waits for the resource-unsubscribe reply before sending log unsubscriptions. Rapid visibility changes launch independent tasks with captured, potentially obsolete visibility values.  
   **Fix:** Use one subscription reconciler driven by current visibility and connection generation. Check both after every suspension. Cancel obsolete history loading; unsubscribe resources and logs together without waiting on an unrelated acknowledgement first. Track acknowledged subscriptions rather than adding to `followedLogs` before success.

6. **P2 | Confirmed | Log grouping and rendering repeatedly process unchanged text.**  
   [PanelQueries.swift:47](macos/Sources/RunDev/Store/PanelQueries.swift:47), [PanelRows.swift:30](macos/Sources/RunDev/Views/Panel/PanelRows.swift:30), [Model.swift:31](macos/Sources/RunDev/Store/Model.swift:31).  
   **Mechanism:**
   - `visibleLogs` trims and filters the retained history on each access; `PanelList` requests it once for emptiness and again through grouping.
   - `visibleLogGroups` repeatedly inserts at index zero, making a single-source group quadratic to construct.
   - Each rendered line reruns URL matching and constructs an attributed string. This is confirmed repeated matching, not a claim that the regex literal recompiles.
   - Pagination limits groups, not lines: one group can eagerly render all 500 retained lines.
   - A group’s ID is its oldest line’s ID. Once trimming starts, a continuous single-source group changes identity repeatedly.

   **Fix:** Cache link ranges or prepared text per retained log ID, evicting alongside logs. Build groups with append followed by one reversal. Cache the filtered/grouped result by log revision, search and filter. Use stable group identity and paginate or lazily render individual lines.

7. **P2 | Confirmed | Batching bounds queued messages but leaves substantial per-message work.**  
   [AppStore.swift:165](macos/Sources/RunDev/Store/AppStore.swift:165), lines 205-209, 232 and 309-333.  
   **Mechanism:** A drain applies up to 2,000 messages in one main-actor turn. Each log event appends individually, trims the front of the 500-element array, and updates `lastPoll`. Repeated overflow drains can launch overlapping snapshot-recovery tasks. The inbox bounds message count, not aggregate payload bytes.  
   **Fix:** Coalesce log events into one append/trim per drain; use bounded batches to preserve responsiveness. Permit only one recovery snapshot at a time. Add a byte budget and avoid updating an unused timestamp for every log event.

8. **P2 | Confirmed | Resource changes still invalidate structural queries and summaries.**  
   [AppStore.swift:84](macos/Sources/RunDev/Store/AppStore.swift:84), [AppStore.swift:288](macos/Sources/RunDev/Store/AppStore.swift:288), [PanelQueries.swift:27](macos/Sources/RunDev/Store/PanelQueries.swift:27), [PanelView.swift:103](macos/Sources/RunDev/Views/Panel/PanelView.swift:103).  
   **Mechanism:** The resource lookup is now linear and unchanged figures are skipped. Changed metrics still mutate observable `projects`, which also backs health, attention, grouping, badges and settings rows. `groupedServices` allocates `Dictionary(grouping:)` every access; deploy filtering/sorting and domain filtering are evaluated twice per list render. `PanelHeader` evaluates `health` three times, each invoking further service flattening/counting.  
   **Fix:** Separate metrics from structural/status state. Cache derived lists against their actual dependencies, and compute each once per render. Maintain counts and attention independently of CPU/RAM. Existing snapshot-time sorting is appropriately outside rendering.

9. **P2 | Confirmed animation churn; hidden CPU suspected | Visibility still does not reach kit animation controls.**  
   [RunDevApp.swift:31](macos/Sources/RunDev/RunDevApp.swift:31), [PulseDot.swift:31](macos/Vendor/mac-kit/Sources/Kit/PulseDot.swift:31), [RelativeTime.swift:15](macos/Vendor/mac-kit/Sources/Kit/RelativeTime.swift:15).  
   **Mechanism:** Neither app window wires `trackPanelVisibility()`. `StarOffer` therefore sees the default `panelVisible = true`. `PulseDot` ignores visibility and reduced motion, and replaces its layers and infinite animation on every representable update. `RelativeTime` has an unconditional minute timeline; its current consumers are in More Apps settings, not the main panel.  
   **Fix:** Drive subscriptions and kit visibility from actual window visibility/occlusion. Preserve pulse layers and change animations only on state transitions. Suspend timelines while their window is hidden. Actual offscreen CPU remains unverified.

10. **P2 | Confirmed conditional retention | The new `gh` wrapper can wait indefinitely.**  
    [SettingsModel.swift:68](macos/Sources/RunDev/Store/SettingsModel.swift:68), lines 93-111.  
    **Mechanism:** An untracked detached task blocks in `readDataToEndOfFile()` and `waitUntilExit()`, with no deadline, cancellation propagation, or output cap. A hung `gh` or descendant retaining stdout keeps the process, pipe, worker and awaiting caller alive. The star action retains AppStore and leaves `starring` true. Startup’s `refreshStar()` can also remain suspended.  
    **Fix:** Use one process runner with asynchronous bounded output, a deadline, and process-group termination on timeout/cancellation. Retain the operation handle and reset UI state on every completion path.

11. **P2 | Confirmed | New action menus bypass shared in-flight protection.**  
    [ServiceRows.swift:27](macos/Sources/RunDev/Views/Panel/ServiceRows.swift:27), line 117; [AppStoreActions.swift:19](macos/Sources/RunDev/Store/AppStoreActions.swift:19).  
    **Mechanism:** Start/stop/restart/diagnose/deploy menu presses create independent tasks without using `InFlightActions`. Repeated presses create duplicate client requests and suspended callers even if daemon-side action IDs deduplicate execution. Closing diagnosis does not cancel its request; repeated diagnosis of the same service also permits an older answer to overwrite a newer one.  
    **Fix:** Guard actions in the store so every entry point shares protection. Give diagnosis one task and generation ID; cancel superseded or dismissed requests.

12. **P3 | Confirmed | Diagnosis Markdown is parsed in `body`.**  
    [DiagnosisCard.swift:23](macos/Sources/RunDev/Views/Panel/DiagnosisCard.swift:23).  
    **Mechanism:** Each evaluation reconstructs the attributed Markdown answer on the main actor. The cost scales with answer length and subsequent invalidations.  
    **Fix:** Prepare once when the answer changes, retaining the prepared value with that diagnosis. Offload preparation if answers can be large.

13. **P3 | Confirmed | Registry icons accumulate across registry revisions.**  
    [MoreAppsStore.swift:109](macos/Sources/RunDev/Store/MoreAppsStore.swift:109), lines 164-171; [RegistryStore.swift:28](macos/Sources/RunDevCore/Registry/RegistryStore.swift:28).  
    **Mechanism:** Changed icons intentionally use new paths. Neither the in-memory `icons` dictionary nor disk cache removes paths absent from the latest registry. The 32-entry registry cap bounds one revision, not historical icons.  
    **Fix:** Reconcile cached paths after accepting a registry. Keep current icons plus a bounded fallback/LRU allowance; enforce a disk budget.

14. **P3 | Confirmed | More Apps eagerly loads assets and continues refresh work after dismissal.**  
    [AppStore.swift:81](macos/Sources/RunDev/Store/AppStore.swift:81), [MoreAppsStore.swift:55](macos/Sources/RunDev/Store/MoreAppsStore.swift:55), lines 118-183.  
    **Mechanism:** Startup synchronously loads the registry and constructs its images on the main actor even if settings is never opened. Refresh performs disk reads/writes and installed-app scans there too. `readInstalled()` runs before the duplicate-refresh guard and again after a successful download. The untracked appearance task continues fetching icons after the pane closes.  
    **Fix:** Load icons lazily on pane entry, move file work off the main actor, guard before scanning, and skip unchanged publications. Keep a cancellable refresh task and stop optional icon fetching when hidden. This is finite background work, not a polling loop or proven retain cycle.

15. **P3 | Confirmed | Deleted sources and expired deploy state remain retained.**  
    [AppStore.swift:153](macos/Sources/RunDev/Store/AppStore.swift:153), line 272; [AppStoreActions.swift:79](macos/Sources/RunDev/Store/AppStoreActions.swift:79), lines 109-113.  
    **Mechanism:** Log following adds sources but never removes deleted ones until panel close/disconnection. Expired deploy tokens/titles remain stored, including for removed projects. Growth follows distinct names encountered, not elapsed time alone.  
    **Fix:** Reconcile removed subscriptions and prune deploy state on snapshots, removals and deploy interactions. No cleanup timer is necessary.

16. **P3 | Confirmed | Update cleanup is incomplete despite the overlap fix.**  
    [AboutModel.swift:135](macos/Sources/RunDev/Store/AboutModel.swift:135), lines 166-185.  
    **Mechanism:** `updating` now prevents overlapping installations. However, the completed `installer` is never cleared, retaining its process/output-handle state. After one installer failure, a retry failing before launching a replacement can leave `updating` true because the old `installer` remains non-nil. UUID download directories/archives are never removed; the installer cleans its separate staging directory only.  
    **Fix:** Clear `installer` on every termination, close owned handles, and give downloaded files explicit ownership through cleanup on failure or installer completion. The weak termination handler is not a demonstrated retain cycle. Restart’s short-lived shell intentionally outlives the app.

17. **P3 | Confirmed lifecycle weakness | App loops have no cancellation-aware owner.**  
    [RunDevApp.swift:15](macos/Sources/RunDev/RunDevApp.swift:15), [AppStore.swift:112](macos/Sources/RunDev/Store/AppStore.swift:112).  
    **Mechanism:** Startup, reconnect and the 15-minute release loop have no stored handles or stop path. Both loops swallow sleep cancellation. If cancelled, the release loop can spin between immediately failing sleeps and checks that immediately return. Normally these tasks deliberately retain an app-lifetime store; that is not growing leakage.  
    **Fix:** Store lifecycle task handles, provide explicit shutdown, break on cancellation, and close transport on failed/cancelled attempts. Keep release checking independent of daemon connection success.

18. **P3 | Confirmed | Production render probes and settings filesystem work remain.**  
    [Probe.swift:23](macos/Sources/RunDev/Store/Probe.swift:23), [SettingsModel.swift:38](macos/Sources/RunDev/Store/SettingsModel.swift:38), [Panes.swift:118](macos/Sources/RunDev/Views/Settings/Panes.swift:118).  
    **Mechanism:** Every probe still inserts geometry/preference nodes. Cloak rendering still walks service ancestors and reads configuration synchronously. `settingsRevision` supplies invalidation, not caching.  
    **Fix:** Enable probes only in render/replay mode. Cache settings/configuration and Cloak checks, refreshing on pane entry and relevant changes.

The retained logs array is bounded at 500 entries; it is not an unbounded-history leak. Registry payloads are capped at 64 KiB and 32 entries; downloads enforce byte limits and invalidate their sessions. Installed-app results replace the previous dictionary. VendorMark has only two supported cache keys, and the mesh image is a singleton.

The earlier audit’s status is:

| Earlier finding | Current status |
|---|---|
| P1 #1: event backlog and closed-panel logs | Main backlog fixed by `MessageInbox`; visibility/history reconciliation and overflow recovery remain incomplete, findings 5 and 7. |
| P1 #2: indefinitely pending requests | Ordinary unanswered/malformed replies now finish. Blocking writes, cancellation registration and lack of an admission cap remain, findings 2-3. |
| P1 #3: concurrent reconnect loops | `starting` prevents overlapping loops. Close-before-install and explicit lifecycle cleanup remain, findings 4 and 17. |
| P1 #4: old-reader teardown | Per-attempt pending/hello state is isolated. Descriptor-lifetime race remains, finding 1. |
| P2 #5: blocking transport | Handshake moved off the main actor; blocking writes remain. |
| P2 #6: autorelease accumulation | Addressed by a per-frame `autoreleasepool`; runtime RSS effect unmeasured. |
| P2 #7: framing/duplicate decoding | Incremental scanning, batch compaction, reused decoder and frame cap added. [DaemonConnection.swift:192](macos/Sources/RunDevCore/DaemonConnection.swift:192) still performs two top-level decodes per frame. **P3, confirmed:** unify routing and payload decoding while preserving incompatible-hello rejection. |
| P2 #8: quadratic resource handling | Lookup and unchanged-write issues fixed; broad invalidation and repeated queries remain, finding 8. |
| P2 #9: visibility/animation | Open, finding 9. |
| P2 #10: overlapping updates | Fixed by `updating`; cleanup/retry issues remain, finding 16. |
| P3 #11: stale sources/tokens | Open, finding 15. |
| P3 #12: per-render timestamp formatter | Fixed: [SheetFields.swift:163](macos/Sources/RunDev/Store/SheetFields.swift:163) shares one formatter. |
| P3 #13-14: probes/settings I/O | Open, finding 18. |
| P3 #15: detached Markdown cancellation | Still open in [LongText.swift:31](macos/Vendor/mac-kit/Sources/Kit/LongText.swift:31), still unused by RunDev. **P3, confirmed:** propagate cancellation and coalesce obsolete parsing jobs. |

Top five fixes by expected gain, not measured savings:

1. **Cache and incrementally prepare logs; bound rendered lines.** Largest likely CPU improvement during sustained output.
2. **Serialize visibility/subscription reconciliation and cancel obsolete history loading.** Removes unnecessary closed-panel work.
3. **Finish transport lifetime, deadlines and cancellation handling.** Highest protection against retained tasks, blocked workers and broken reconnects.
4. **Separate resource metrics from structural state and cache derived queries.** Reduces repeated work across the panel, settings and menu-bar label.
5. **Wire actual visibility into animations and preserve pulse layers.** Removes confirmed layer churn; hidden-window CPU savings need runtime verification.