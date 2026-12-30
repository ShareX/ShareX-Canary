import { strict as assert } from "node:assert";
import { test } from "node:test";

import { scrub } from "./analysis";
import { rescrub } from "./app";
import { reportSchema } from "./schema";

test("redacts quoted credentials and Bearer tokens while preserving JSON and safe fields", () => {
  const json = String.raw`{"access_token":"fake\"token","account":"fake user","authorization":"Bearer fake-json","state":"retrying"}`;
  const clean = scrub(json + "\nAuthorization: Bearer X\nBearer test-token\nVersion: 0.8.0");
  assert.equal(
    clean,
    '{"access_token":"<redacted>","account":"<redacted>","authorization":"<redacted>","state":"retrying"}\n' +
      "Authorization: <redacted>\nBearer <redacted>\nVersion: 0.8.0",
  );
  assert.equal(scrub(clean), clean);
  assert.equal(
    scrub('{"account":\n  "fake user", "state":"retrying"}'),
    '{"account":\n  "<redacted>", "state":"retrying"}',
  );
});

test("ingest re-scrubs old localized reports and flattened event samples", () => {
  const stamp = "2026-01-01 12:00:00.000";
  const time = "2026-01-01T12:00:00Z";
  const content = [
    stamp + " - ShareX starting.",
    stamp + " - WARN: Clipboard text upload failed: 錯誤訊息:",
    "Request refused.",
    "標頭:",
    "X-Test: fixture-private-header",
    "回應文字:",
    '{"account":"fixture-private-account"}',
    stamp + " - fixture-private-timestamped-body",
    "堆疊追蹤：",
    "Request refused.",
    stamp + " - WARN: Text upload failed: Timeout",
    stamp + " - Ready",
  ].join("\n") + "\n";
  const report = reportSchema.parse({
    schemaVersion: 1,
    redactionVersion: 1,
    installId: "00000000-0000-4000-8000-000000000001",
    clientReportId: "00000000-0000-4000-8000-000000000002",
    trigger: "manual",
    app: { version: "0.7.0", buildFlavor: "canary" },
    os: { family: "linux" },
    window: { kind: "24h", start: time, end: time },
    logs: [{ fileName: "ShareX-Log.txt", content }],
    events: [
      {
        kind: "error_line",
        messageTemplate: "Clipboard text upload failed: 錯誤訊息:",
        sampleMessage: "Clipboard text upload failed: 錯誤訊息: X-Test: fixture-private-sample",
      },
      {
        kind: "error_line",
        messageTemplate: "Request refused",
        sampleMessage: 'Request refused {"client_secret":"fixture-private-json","state":"retrying"} Authorization: <redacted> fixture-private-bearer',
      },
      {
        kind: "error_line",
        messageTemplate: "Response clipped",
        sampleMessage: 'Response clipped {"access_token":"fixture-private-truncated',
      },
    ],
  });
  const clean = rescrub(report);
  assert.equal(clean.redactionVersion, 2);
  assert.doesNotMatch(JSON.stringify(clean), /fixture-private/);
  assert.equal(clean.events[0]?.sampleMessage, "Clipboard text upload failed: <redacted>");
  assert.equal(
    clean.events[1]?.sampleMessage,
    'Request refused {"client_secret":"<redacted>","state":"retrying"} Authorization: <redacted>',
  );
  assert.equal(
    clean.logs[0]?.content,
    [
      stamp + " - ShareX starting.",
      stamp + " - WARN: Clipboard text upload failed: <redacted>",
      stamp + " - WARN: Text upload failed: Timeout",
      stamp + " - Ready",
      "",
    ].join("\n"),
  );
});
