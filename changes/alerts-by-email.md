---
kind: added
upgrade_note: Optional. Add an [alert_email] section to secrets/cloud.toml (smtp_host, smtp_port, tls, username, password, from, to) and restart pos_cloud to email newly-opened alerts. Nothing changes without it.
---
- **Alerts can be emailed.** With your own SMTP server in `cloud.toml`, every newly-opened alert
  batch is one email to up to ten addresses, beside the webhook. TLS is always used and the
  certificate checked; the credentials are yours, never logged or shown, and you rotate them by
  editing the file and restarting (ADR-0282).
