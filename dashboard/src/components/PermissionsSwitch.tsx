// Whether a store checks each person's own permissions, and the one way to change it
// ([ADR-0272](../../../docs/adr/0272-a-store-moves-to-per-person-permissions-once-it-is-ready-and-the-switch-is-retired.md)).
//
// `permissions.enforced` is not a setting any more: the console never offers it as one. A store
// that does not check yet is shown what keeps it from being ready — people with no role, everyday
// acts nobody there may do, acts nobody there may approve — each fixed in People; once the cloud's
// readiness read says it is ready, **Bật kiểm tra quyền từng người** moves it, after a confirmation.
// A store that checks can be paused, the recorded way back, behind a confirmation of its own. The
// cloud re-checks both (the move is refused unless ready), and the edge stays the authority.
//
// Like the readiness read it shows, it names roles and counts people; it names no person, and
// nothing about what anybody did at the till is read.

import { createSignal, Show } from "solid-js";

import { enforcePermissions, pausePermissions } from "../api/permissions-switch";
import type { MissingPermission, PermissionsReadiness } from "../api/schemas";
import { t, tFromServer } from "../i18n";
import { apiMessage } from "../lib/errors";
import { screenHref } from "../state/screens";
import { actingAdmin } from "../state/session";
import { Banner, Button } from "./ui";
import { ConfirmDialog } from "./kit";
import { toast } from "./Toast";

const names = (permissions: readonly MissingPermission[]) =>
  permissions.map((permission) => tFromServer(`permission.${permission.id}`, permission.id)).join(", ");

/** Who may move or pause a store: the console roles holding `console.people.manage`. */
const managesPeople = () => ["owner", "admin"].includes(actingAdmin()?.role ?? "");

/** What keeps a store from being ready, each fixed in People. */
function Blockers(props: { readiness: PermissionsReadiness; people: string }) {
  return (
    <div class="flex flex-col gap-1">
      <p class="text-sm text-ink">{t("readiness.blockedBy")}</p>
      <Show when={props.readiness.people_without_role > 0}>
        <p class="text-sm text-danger">
          {t("readiness.peopleWithoutRole", { count: props.readiness.people_without_role })}
        </p>
      </Show>
      <Show when={props.readiness.roles.length === 0}>
        <p class="text-sm text-danger">{t("readiness.noRoles")}</p>
      </Show>
      <Show when={(props.readiness.uncovered ?? []).length > 0}>
        <p class="text-sm text-danger">
          {t("readiness.uncovered", { names: names(props.readiness.uncovered ?? []) })}
        </p>
      </Show>
      <Show when={(props.readiness.without_approver ?? []).length > 0}>
        <p class="text-sm text-danger">
          {t("readiness.withoutApprover", { names: names(props.readiness.without_approver ?? []) })}
        </p>
      </Show>
      <a class="text-sm text-accent underline" href={props.people}>
        {t("readiness.fixInPeople")}
      </a>
    </div>
  );
}

export function PermissionsSwitch(props: {
  tenant: string;
  store: string;
  readiness: PermissionsReadiness;
  onChanged: () => void;
}) {
  const [asking, setAsking] = createSignal<"enforce" | "pause" | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  const people = () => screenHref("people", props.tenant, "");

  const confirmSwitch = async () => {
    const act = asking();
    setBusy(true);
    setFailure("");
    try {
      await (act === "enforce" ? enforcePermissions : pausePermissions)(props.tenant, props.store);
      toast.ok(t(act === "enforce" ? "readiness.enforced" : "readiness.paused"));
    } catch (caught) {
      setFailure(apiMessage(caught));
    } finally {
      setAsking(null);
      setBusy(false);
      props.onChanged();
    }
  };

  return (
    <div class="flex flex-col gap-2" data-testid="permissions-switch">
      <Show
        when={props.readiness.enforced}
        fallback={
          <div class="flex flex-col gap-2">
            <p role="status" class="text-sm font-medium text-ink">{t("readiness.notChecking")}</p>
            <Show
              when={props.readiness.ready}
              fallback={
                <Blockers readiness={props.readiness} people={people()} />
              }
            >
              <p class="text-sm text-ink">{t("readiness.readyToCheck")}</p>
            </Show>
            <Show when={managesPeople()}>
              <div>
                <Button
                  disabled={busy() || !props.readiness.ready}
                  onClick={() => setAsking("enforce")}
                >
                  {t("readiness.enforce")}
                </Button>
              </div>
            </Show>
          </div>
        }
      >
        <p role="status" class="text-sm font-medium text-ink">{t("readiness.checking")}</p>
        <Show when={managesPeople()}>
          <div>
            <Button variant="secondary" disabled={busy()} onClick={() => setAsking("pause")}>
              {t("readiness.pause")}
            </Button>
          </div>
        </Show>
      </Show>
      <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <ConfirmDialog
        open={asking() !== null}
        title={t(asking() === "pause" ? "readiness.pause" : "readiness.enforce")}
        message={t(asking() === "pause" ? "readiness.pauseConfirm" : "readiness.enforceConfirm")}
        confirmLabel={t(asking() === "pause" ? "readiness.pause" : "readiness.enforce")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        danger={asking() === "pause"}
        busy={busy()}
        onConfirm={() => void confirmSwitch()}
        onCancel={() => setAsking(null)}
      />
    </div>
  );
}
