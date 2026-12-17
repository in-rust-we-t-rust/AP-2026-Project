# Pirate Archipelago: in-rust-we-t-rust

Our entry for the Advanced Programming 2026/27 project (University of Trento): an autonomous
Ship and two Islands for the *Pirate Archipelago* game, written in Rust on top of the course
Common Code.

## Overview

The Ship sails a hex-grid archipelago, collects Clues from Islands, and tries to declare the
Treasure's cell before the others. It never trusts other Ships blindly: Clues from letters are
checked against what the Islands proved, and anyone caught lying is ignored from then on.

```
Admiralty ⇄ link ⇄ Brain ─┬─ knowledge   (ClueBook, island chart, occupied cells)
                          ├─ declare     (when to declare the Treasure)
                          ├─ mooring     (what to do at an Island)
                          ├─ pathfinding (A* with the wind)
                          └─ diplomacy   (fight, flee, letters, alliances)
```

## How the Ship plays a round

The Brain tries these in order and takes the first answer: **declare or hunt the Treasure**,
**use the Island** it is moored at, **fight or flee**, **sail** to the next Island, otherwise `Hold`.

### Knowledge: the `ClueBook`
- **`certain`**: the cells allowed by every Island Clue. Islands never lie, so the Treasure is always here.
- **`likely`**: `certain` narrowed by rumours (letters, Clues inherited from sunk Ships).
- **`liars`**: Ships whose Clue no certain cell satisfies. They are blacklisted for good.

### Pathfinding
A* over `(cell, round, hull)`. The wind of every round is deterministic from the weather seed, so the
Ship plans ahead: if a course is blocked by the wind it waits for the first round in which it is
open. Land, other Ships and rocks it cannot afford are never entered. It compares a rock-free route with
a shorter one over rocks and takes the rocks only if they save enough rounds.

### Declaring the Treasure
A wrong declaration tells everyone the Treasure is near us, so the Ship compares two costs: the
rounds to try the remaining candidate cells, and the rounds to get one more Clue from an Island.
It declares when it is not slower than the next Clue and no rival is closer to the candidates.

### Mooring
At an Island the Ship asks for a Clue, waits if told to, and leaves when the Treasure is proven,
when it holds the Island's full-strength Clue, when the Island refuses or repeats itself, when it is in
danger, or when waiting would cost more than it is worth.

### Diplomacy
One module that gives the Brain a single decision per round, plus the letters to send.

- **Blacklist of liars**, as above. Letters to them are dropped.
- **Bombardment**: priority to whoever fired at us, then betrayers, then liars. Only at visible,
  non-allied Ships in range, and only when the shot is safe.
- **Flee**: while an attacker is within bombard range the Ship moves to the legal cell farthest
  from it, and stops as soon as it is out of range.
- **Alliances** can be switched on or off. When on, it accepts and proposes alliances and breaks
  them with hostile allies.
- **Posture** sets the temperament:

| Posture | Fires at | Flees? |
|---|---|---|
| `Peaceful` | only Ships that fired at us | yes |
| `Retaliatory` (default) | also Ships that lied to us or broke an alliance | yes |
| `Aggressive` | every visible Ship that is not an ally | no |

### Channel with the Admiralty
The `link` module turns messages into calls on the `Strategy` trait and sends back the answer.
It gives the Brain the round deadline minus a safety margin, skips a submission that would arrive
late, never blocks on send, and logs every round with its own span.

## Islands

- **`InRustWeTrust1`**: 2 berths. After 3 rounds moored, the Ship gets the full-strength Clue.
- **`InRustWeTrust2`**: 3 berths and 4 levels. Each visit costs less waiting than the last
  (10, 8, 6, 4 rounds) and gives a sharper Clue. It also repairs the hull.

Both are deterministic and never panic.

## Build and test

Rust 1.85+, edition 2024, with `clippy::pedantic` denied and `unsafe_code` forbidden.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --lib --bins
```