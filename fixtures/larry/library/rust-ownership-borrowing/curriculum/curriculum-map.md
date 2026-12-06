# Rust ownership & borrowing curriculum map

| Unit | Depends on | Learner outcome | Evidence of use |
| --- | --- | --- | --- |
| Unit 1 — Ownership | — | Read a move and say when the value stops being usable | the invalidating move, found in an unseen program |
| Unit 2 — Borrows | Unit 1 | Explain the aliasing rule and split a conflicting borrow | a borrow split that compiles |
| Unit 3 — Lifetimes | Unit 2 | Read a signature and say what it promises | the elision rule, stated and applied |
| Unit 4 — Smart pointers | Unit 3 | Choose Box, Rc, Arc, RefCell or Mutex with a reason | a shared mutable node, and its cost |
