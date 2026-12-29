// An edge write the edge refused, or did not answer (ADR-0196 decision 1): its paint is already put
// back, and this says why, in place above what was tapped, until the next tap of the same act. Not
// for money, whose refusal must be dismissed (`RefusalPanel`).

import { Notice } from "../kit/Notice";

export function WriteRefused(props: { readonly message: string | null; readonly outcome: string }) {
  return <Notice message={props.message} class="mb-3" data-outcome={props.outcome} />;
}
