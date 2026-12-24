---
kind: added
upgrade_note: Additive event change. `sales.order_line.added` gains `combo_tax_mode`, `component_shares` and `tax_parts`, written only on a combo line and left off the wire otherwise, so every other line's bytes are unchanged; a reader that predates them taxes a combo line whole at its own class. `PROTOCOL_VERSION` is unchanged.
---
- **A combo is taxed part by part.** A combo line records each component's share of its price by
  standalone price, the tax mode applied and the parts the bill taxes (ADR-0295). The bill taxes
  each part at its own class, or the whole combo at the combo's class where `combo_tax_mode` says
  so, and a per-component report can read the shares under either mode. Voiding one component is
  not offered yet; a combo is voided whole, as `COMBO_COMPONENT_VOID_REFUSE` has it.
