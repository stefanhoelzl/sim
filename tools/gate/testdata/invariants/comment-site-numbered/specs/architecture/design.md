# Design

## 10. Invariants not enforced by types
- **`handle-generation`**: a handle is used only in its generation (fixture).
- **`light-writer`**: a light catch-up changes only memory (fixture).
  A continuation line of the entry.

```text
- not an entry: inside a fenced block
## Not a heading: inside a fenced block
```

### A subsection of the section
- **`sub-entry`**: an entry under a subsection still belongs to the section.

## 11. Limits
- A bullet after the section is no entry.
