// Admin sign-in (ADR-0034, ADR-0119). On success the server sets the session cookie, we mark the
// client authed, and the person goes to the page they were sent here from, or to the front page.

import { A, useLocation, useNavigate } from "@solidjs/router";

import { SignInForm } from "../components/SignInForm";
import { Card } from "../components/ui";
import { t } from "../i18n";
import { usePageName } from "../lib/page-place";
import { setAuthed } from "../state/session";

export function Login() {
  usePageName(() => [t("auth.login.title")]);
  const navigate = useNavigate();
  const location = useLocation<{ from?: string }>();
  const signedIn = () => {
    const to = location.state?.from ?? "/";
    setAuthed(true);
    navigate(to, { replace: true });
  };

  return (
    <div class="mx-auto flex min-h-full max-w-md flex-col justify-center p-4">
      <h1 class="mb-6 text-center text-xl font-semibold text-ink">{t("app.title")}</h1>
      <Card title={t("auth.login.title")}>
        <SignInForm onSignedIn={signedIn} />
        <p class="mt-4 text-center text-sm text-ink-muted">
          <A href="/setup" class="text-accent underline">
            {t("auth.toSetup")}
          </A>
        </p>
      </Card>
    </div>
  );
}
