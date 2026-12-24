---
kind: security
upgrade_note: A webhook already registered at an address in `2001::/23`, `3ffe::/16` or `fe00::/9`, or at an IPv6 subnet anycast address, is no longer delivered to; none is expected, since none of these is a host's address.
---
- **A webhook may not target more reserved IPv6 space.** `pos-cloud`'s SSRF filter now refuses as
  reserved the whole IETF Protocol Assignments block `2001::/23` (RFC 2928, not just its named
  sub-blocks), the returned 6bone block `3ffe::/16` (RFC 3701), the IETF-reserved `fe00::/9`
  (RFC 4291), and IPv6 subnet anycast addresses on a `/64`: the Subnet-Router address (RFC 4291)
  and the reserved anycast identifiers (RFC 2526).
