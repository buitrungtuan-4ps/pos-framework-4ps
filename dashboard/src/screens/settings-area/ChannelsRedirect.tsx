// The old Channels & payments address (`/channels`, ADR-0080) since the screen was removed in UI
// standard v2 step 4.9: every card it had is a Settings group now (sales channels and payment
// methods, QR ordering, delivery app policies, allowed origins), so a bookmark, a ticket's link or
// the open-a-store checklist lands on the group the screen was named for, the sales channels and
// payment methods, from where the other groups are one click away.

import { Navigate } from "@solidjs/router";

import { groupHref } from "./NodeGroup";

export function ChannelsRedirect() {
  return <Navigate href={groupHref("channels")} />;
}
