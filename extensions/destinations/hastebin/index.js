/**
 * Hastebin-compatible text paste uploader (NSH 0.11 Destination Extension).
 *
 * Supports custom Hastebin servers and optional Bearer token authentication
 * stored securely in ShareX's OS keyring (`kind: "secret"`).
 */
export default function activate(host) {
  return host.registerDestination({
    id: "com.getsharex.dest.hastebin",
    name: "Hastebin (Extension)",
    description: "Text paste uploader for Hastebin-compatible servers powered by NSH extensions.",
    categories: ["text"],
    fields: [
      {
        key: "customDomain",
        label: "Server URL",
        kind: "text",
        defaultValue: "https://hastebin.com",
        required: true,
        placeholder: "https://hastebin.com",
      },
      {
        key: "apiKey",
        label: "API Key (Bearer token)",
        kind: "secret",
        defaultValue: "",
        required: false,
        placeholder: "Optional Bearer token",
      },
      {
        key: "syntaxHighlighting",
        label: "Append file extension for syntax highlighting",
        kind: "boolean",
        defaultValue: false,
      },
    ],
    async upload(ctx) {
      const base =
        typeof ctx.settings.customDomain === "string" && ctx.settings.customDomain.trim().length > 0
          ? ctx.settings.customDomain.trim().replace(/\/+$/, "")
          : "https://hastebin.com";
      const apiKey =
        (typeof ctx.secrets.apiKey === "string" && ctx.secrets.apiKey.trim()) ||
        (typeof ctx.settings.apiKey === "string" && ctx.settings.apiKey.trim()) ||
        "";

      const headers = {};
      if (apiKey) {
        headers["Authorization"] = `Bearer ${apiKey}`;
      }

      const body = ctx.file.textContent ?? "";
      const resp = await host.http.request({
        url: `${base}/documents`,
        method: "POST",
        headers,
        body,
        contentType: "text/plain; charset=utf-8",
      });

      if (resp.status < 200 || resp.status >= 300) {
        return {
          ok: false,
          response: resp.body,
          error: `Hastebin upload failed with HTTP ${resp.status}`,
        };
      }

      let key = "";
      try {
        const parsed = JSON.parse(resp.body);
        if (parsed && typeof parsed.key === "string") {
          key = parsed.key.trim();
        }
      } catch {
        return {
          ok: false,
          response: resp.body,
          error: "Hastebin returned invalid JSON",
        };
      }

      if (!key) {
        return {
          ok: false,
          response: resp.body,
          error: "Hastebin response did not contain a paste key",
        };
      }

      let url = `${base}/${key}`;
      if (ctx.settings.syntaxHighlighting === true) {
        const dot = ctx.file.fileName.lastIndexOf(".");
        if (dot > 0 && dot < ctx.file.fileName.length - 1) {
          url += ctx.file.fileName.slice(dot);
        }
      }

      return {
        ok: true,
        url,
        response: resp.body,
      };
    },
  });
}
