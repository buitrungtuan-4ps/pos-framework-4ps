---
kind: changed
---
- **A package screen's buttons are the till's own button, on the till and in the console's
  preview** (ADR-0334). The renderer's `action_button` draws with the kit's `Button`, which moved to
  `packages/ui-kit/` with its press so both front ends can build it.
  - A package button now paints its press, has the till's padding (`px-3`, was `px-4`), and a
    secondary button's label is no longer bold.
  - Its label wraps and the button grows taller, so a long label in any language is never cut. The
    till's own buttons still keep one line.
  - A `variant` this release does not know still draws as a secondary button.
  - The cloud image and the console's isolated CI build copy `packages/ui-kit/` beside the other two
    `packages/` directories, and `xtask mirrored-files` fails on a copy of `Button` or `press` back
    in `ui/src/kit/`.
