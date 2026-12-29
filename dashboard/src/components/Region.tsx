// A part of a screen drawn from one read, which may not have answered yet, or not at all.
//
// "No requests" beside a read still out, or one that failed, tells an accountant there is nothing
// waiting when nobody knows. So what a read holds, its emptiness included, is drawn only once there
// is an answer: until then the shape of it, and after a refusal the reason.

import { type Accessor, type JSX, Show } from "solid-js";

import { t } from "../i18n";
import { type AdminResource, failureOf } from "../lib/resource";
import { Banner, Skeleton } from "./ui";

/** The placeholder while the first read of `of` is out, and nothing once it has been refused. */
export function Waiting(props: { of: AdminResource<unknown>; rows?: number }) {
  return (
    <Show when={props.of.state().state === "loading"}>
      <Skeleton label={t("common.loading")} rows={props.rows ?? 4} />
    </Show>
  );
}

/** What `of` read, once it has: the refusal, the placeholder or `children` over the value. */
export function Region<T>(props: { of: AdminResource<T>; rows?: number; children: (value: Accessor<T>) => JSX.Element }) {
  return (
    <>
      <Show when={failureOf(props.of)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <Show when={props.of.state().state === "ready"} fallback={<Waiting of={props.of} rows={props.rows} />}>
        {props.children(() => props.of.value() as T)}
      </Show>
    </>
  );
}
