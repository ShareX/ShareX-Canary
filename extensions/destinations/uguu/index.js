/**
 * Uguu.se temporary file & image uploader (NSH 0.11 Destination Extension).
 *
 * Streams files directly through ShareX's native Rust HTTP stack via `host.http.uploadFile`
 * so large files never enter the QuickJS heap.
 */
export default function activate(host) {
  return host.registerDestination({
    id: "com.getsharex.dest.uguu",
    name: "Uguu (Extension)",
    description: "Temporary file and image host (uguu.se) powered by NSH extensions.",
    categories: ["file", "image"],
    fields: [
      {
        key: "endpoint",
        label: "Upload endpoint URL",
        kind: "text",
        defaultValue: "https://uguu.se/upload?output=text",
        required: true,
        placeholder: "https://uguu.se/upload?output=text",
      },
    ],
    async upload(ctx) {
      const endpoint =
        typeof ctx.settings.endpoint === "string" && ctx.settings.endpoint.trim().length > 0
          ? ctx.settings.endpoint.trim()
          : "https://uguu.se/upload?output=text";

      const resp = await host.http.uploadFile({
        url: endpoint,
        method: "POST",
        multipartField: "files[]",
        fileHandleId: ctx.file.id,
      });

      if (resp.status < 200 || resp.status >= 300) {
        return {
          ok: false,
          response: resp.body,
          error: `Uguu upload failed with HTTP ${resp.status}`,
        };
      }

      const url = resp.body.trim();
      if (!url) {
        return {
          ok: false,
          response: resp.body,
          error: "Uguu returned an empty response URL",
        };
      }

      return {
        ok: true,
        url,
        response: resp.body,
      };
    },
  });
}
