---
kind: changed
upgrade_note: "The default package's order screen now has a variant per device class (ADR-0312): a terminal draws the bill as a 24rem column beside a three-column menu, a tablet and a phone draw the bill as a bar at the foot of the screen over a three- and two-column menu. A phone's bill is one tap away (the bar) instead of above the menu. The catalogue's `order_layout` gains the optional properties `bill` (`side`, `bar`) and `bill_width` (`narrow`, `medium`, `wide`), and `menu_buttons` gains `columns` (1–6) and `tile_size` (`compact`, `regular`, `large`); a package that sets none draws as before. The demo store gains `POS_DEMO_PROFILE=large-menu` (96 dishes in eight tabs)."
---
- **The order screen is drawn for a real menu, the way the package says** (ADR-0312). The screen
  designer sets, per device class, whether the bill is a column beside the menu or a bar at the foot
  of the screen, how wide its column is, how many columns the menu has and how large a tile is. The
  shipped default gives a terminal a three-column menu beside the bill and a phone a menu that no
  longer moves as dishes are added. The category tabs stay at the top of the menu while it scrolls.
