---- MODULE Worker ----
EXTENDS Naturals
CONSTANT Design
VARIABLES state, active, owner, work, cancelled, held
vars == <<state, active, owner, work, cancelled, held>>

Init == /\ state = "queued"
        /\ active = FALSE /\ owner = FALSE /\ work = 0
        /\ cancelled = FALSE /\ held = FALSE

\* Recover stale ownership under the OS lock. Restore only interrupted
\* running work. A client may have committed Pause or Cancel after the crash.
Recover == /\ ~owner
           /\ owner' = TRUE /\ active' = FALSE
           /\ state' = IF state = "running" \/ (Design = "all" /\ active)
                        THEN "queued" ELSE state
           /\ UNCHANGED <<work, cancelled, held>>

Claim == /\ owner /\ state = "queued" /\ work < 2
         /\ (~active \/ Design = "early")
         /\ state' = "running" /\ active' = TRUE /\ work' = work + 1
         /\ UNCHANGED <<owner, cancelled, held>>

Pause == /\ state \in {"running", "queued"}
         /\ held' = TRUE /\ state' = "paused"
         /\ UNCHANGED <<active, owner, work, cancelled>>

Resume == /\ state \in {"paused", "failed"}
          /\ held' = FALSE /\ state' = "queued"
          /\ UNCHANGED <<active, owner, work, cancelled>>

Cancel == /\ state \notin {"cancelled", "complete"}
          /\ cancelled' = TRUE /\ state' = "cancelled"
          /\ UNCHANGED <<active, owner, work, held>>

\* "queued" is a stop acknowledgment, e.g. on a policy change.
\* A publication racing Pause may settle to complete. Cancellation is terminal.
Settle == /\ owner /\ work > 0
          /\ active' = FALSE /\ work' = work - 1
          /\ \E result \in {"complete", "failed", "queued"} :
             state' = IF state = "running" \/ Design = "blind"
                          \/ (result = "complete" /\ ~cancelled)
                      THEN result ELSE state
          /\ UNCHANGED <<owner, cancelled, held>>

Crash == /\ owner /\ owner' = FALSE /\ work' = 0
         /\ UNCHANGED <<state, active, cancelled, held>>

Spec == Init /\ [][Recover \/ Claim \/ Pause \/ Resume \/ Cancel \/ Settle \/ Crash]_vars
CancellationWins == cancelled => state = "cancelled"
OneWriter == work <= 1
PauseSurvives == held => state \in {"paused","complete","cancelled"}
Owned == work > 0 => active /\ owner
====
