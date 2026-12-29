import { For, createMemo, type Accessor, type JSX } from "solid-js";

// A list that is read again keeps its rows. `<For>` keys by the object, and every read brings new
// objects, so each poll tore every card down: a tab's name being typed lost its focus and the
// keyboard with it, and a tap across the rebuild was lost. Keyed by its id, a row stays while its
// item is listed and only what changed in it is drawn.
export function KeyedFor<T>(props: {
  each: readonly T[];
  by: (item: T) => string;
  fallback?: JSX.Element;
  children: (item: Accessor<T>) => JSX.Element;
}) {
  const byKey = createMemo(() => new Map(props.each.map((item) => [props.by(item), item])));
  return (
    <For each={[...byKey().keys()]} fallback={props.fallback}>
      {(key) => {
        // The last one seen while a row on its way out is still drawn.
        const item = createMemo<T>((last) => byKey().get(key) ?? last, byKey().get(key) as T);
        return props.children(item);
      }}
    </For>
  );
}
