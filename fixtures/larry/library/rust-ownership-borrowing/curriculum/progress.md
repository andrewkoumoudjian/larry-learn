# Rust ownership & borrowing progress

## Initial placement

| Dependency / concept | Observed evidence | Date | Starting-point implication |
| --- | --- | --- | --- |
| ownership and moves | read a move off a snippet and named the drop point | 2026-11-06 | place moves at 2 |
| borrows | could state the aliasing rule but not apply it | 2026-11-06 | place borrows at 2 |
| lifetimes | recognised a lifetime parameter by name only | 2026-11-06 | place lifetimes at 2 |

## Concept evidence

| Concept | Status | Observed evidence | Date | Next action |
| --- | --- | --- | --- | --- |
| moves | 4/5 | found the invalidating move in a 20-line program | 2026-11-18 | review at 14 days |
| borrows | 4/5 | split a borrow so the mutable one ends first | 2026-11-20 | review at 14 days |
| lifetimes | 3/5 | review fail: elided a lifetime the compiler cannot elide | 2026-12-04 | repair, then a cold re-test |
| smart pointers | 5/5 | teach-back plus the RefCell panic edge case | 2026-11-29 | review at 30 days |
| interior mutability | 4/5 | replaced a RefCell with a Mutex across a thread | 2026-11-27 | review at 14 days |
