# Requirements Document

## Introduction

The Ghost ReaderIndex is fed by the Bus subscriber. Two behaviours currently lose data: a Checkpoint event removes index entries whose records are still in storage, and a Lagged error leaves missed records unreadable until restart. This feature removes both losses. Checkpoint events stop pruning the index, and a lag triggers a re-seed from storage using the same function that seeds the index at startup.

## Glossary

- **ReaderIndex**: The in-memory ordered map from sequence number to IndexEntry, read by the Ghost read endpoint.
- **IndexEntry**: A record's offset and length in master.dat.
- **Subscriber**: The background task that receives Bus events and applies them to the ReaderIndex.
- **Bus**: The broadcast channel that carries RangeUpdate and Checkpoint events.
- **Checkpoint_Event**: A Bus event carrying last_seq that signals a WAL truncation.
- **Lag**: A RecvError::Lagged(n) result, where n is the number of Bus events the Subscriber missed.
- **StorageEngine**: The custom storage engine that owns the range map, master.dat and wal.log.
- **Seed_Function**: The single function that reads QueryStorage::range_entries and adds them to the ReaderIndex through ReaderIndex::seed.
- **Reseed**: A run of the Seed_Function triggered by a Lag.
- **Insert_If_Absent**: The ReaderIndex::seed rule that adds an entry only when its sequence number is not already present.
- **Ghost_Read_Endpoint**: The `/ghost/read/:id` route.
- **Blocking_Pool**: The Tokio pool used by spawn_blocking.

## Requirements

### Requirement 1: Checkpoint keeps entries

**User Story:** As a Ghost user, I want records to stay readable after a checkpoint, so that WAL truncation never hides stored data.

#### Acceptance Criteria

1. WHEN the ReaderIndex applies a Checkpoint_Event, THE ReaderIndex SHALL retain every entry present before the event.
2. THE ReaderIndex SHALL hold no field that records the last_seq of a Checkpoint_Event.
3. WHEN the Subscriber receives a Checkpoint_Event, THE Subscriber SHALL log the event and its last_seq at info level.

### Requirement 2: Lag recovery

**User Story:** As an operator, I want the Subscriber to recover from a lag, so that missed Bus events do not leave records unreadable.

#### Acceptance Criteria

1. WHEN the Subscriber receives a Lag, THE Subscriber SHALL log a warning that contains the value n.
2. WHEN the Subscriber receives a Lag, THE Subscriber SHALL run a Reseed on the Blocking_Pool.
3. WHEN a Lag occurs, THE Subscriber SHALL finish the Reseed before it receives the next Bus event.
4. WHEN a Reseed finishes, THE Subscriber SHALL log the number of entries read from storage and the number added to the ReaderIndex at info level.
5. IF the Reseed task fails, THEN THE Subscriber SHALL log the failure at error level and continue receiving Bus events.
6. IF the Subscriber receives RecvError::Closed, THEN THE Subscriber SHALL log at error level and stop.

### Requirement 3: Readability after lag

**User Story:** As a Ghost user, I want every committed record to be readable after a lag, so that I never need a server restart to read my data.

#### Acceptance Criteria

1. WHEN a Reseed finishes, THE Ghost_Read_Endpoint SHALL return every record committed to the StorageEngine before the Reseed began.
2. WHEN a Reseed runs, THE ReaderIndex SHALL keep every entry already present unchanged.
3. WHEN a Reseed runs, THE ReaderIndex SHALL add each storage entry whose sequence number is absent, using Insert_If_Absent.

### Requirement 4: Single seeding function

**User Story:** As a maintainer, I want one seeding function, so that startup and lag recovery cannot diverge.

#### Acceptance Criteria

1. WHEN the server starts, THE System SHALL seed the ReaderIndex by calling the Seed_Function.
2. WHEN a Lag occurs, THE Subscriber SHALL seed the ReaderIndex by calling the Seed_Function.

### Requirement 5: Constraints and regression safety

**User Story:** As a maintainer, I want the change to respect project rules and the existing test suite, so that nothing regresses.

#### Acceptance Criteria

1. THE System SHALL pass all 166 existing tests (159 unit, 7 integration), except that the assertions of reader_index `test_checkpoint_prunes_old_entries` and subscriber `lag_is_logged_and_survived_then_close_stops_the_task` may change to match Requirements 1 to 3.
2. THE System SHALL keep every other existing test unchanged apart from call-site signature updates.
3. THE System SHALL build with 0 warnings under cargo build and cargo test.
4. THE System SHALL use parking_lot locks and no std::sync locks in the changed code.
5. THE System SHALL contain no unwrap or expect calls outside test code in the changed code.
6. THE System SHALL keep the master.dat format `[ID] | [APP] | [DATA]\n` and all StorageEngine behaviour unchanged.
7. THE System SHALL add no new crate dependencies.

## Out of Scope

- Adding a publisher of Checkpoint_Event.
- Re-syncing the ReaderIndex after RecvError::Closed.
- Changing the Bus capacity.
