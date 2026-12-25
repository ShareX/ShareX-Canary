import { Extensions } from "nsh/extensions";
import { DestinationHost } from "sharex/destinations";

const providers = new Map();

const hostApi = {
  apiVersion: "1.0",
  registerDestination(spec) {
    if (!spec || typeof spec.id !== "string" || typeof spec.upload !== "function") {
      throw new TypeError("registerDestination requires { id, name, categories, fields, upload }");
    }
    providers.set(spec.id, spec);
    const meta = {
      id: spec.id,
      name: spec.name ?? spec.id,
      description: spec.description ?? null,
      categories: Array.isArray(spec.categories) ? spec.categories : ["file"],
      fields: Array.isArray(spec.fields) ? spec.fields : [],
    };
    DestinationHost.register(JSON.stringify(meta));
    return () => {
      providers.delete(spec.id);
      DestinationHost.unregister(spec.id);
    };
  },
  http: {
    async uploadFile(options) {
      const raw = await DestinationHost.httpUploadFile(JSON.stringify(options));
      return JSON.parse(raw);
    },
    async request(options) {
      const raw = await DestinationHost.httpRequest(JSON.stringify(options));
      return JSON.parse(raw);
    },
  },
};

async function runUploadLoop() {
  while (true) {
    const raw = await DestinationHost.nextUploadCall();
    if (raw === null || raw === undefined) {
      break;
    }
    const call = JSON.parse(raw);
    (async () => {
      try {
        const provider = providers.get(call.providerId);
        if (!provider) {
          DestinationHost.completeUpload(
            call.callId,
            JSON.stringify({
              ok: false,
              error: `Destination extension provider '${call.providerId}' is not registered.`,
            }),
          );
          return;
        }
        const outcome = await provider.upload(call.ctx);
        DestinationHost.completeUpload(
          call.callId,
          JSON.stringify(outcome ?? { ok: false, error: "Extension returned an empty upload outcome." }),
        );
      } catch (err) {
        const msg = err && err.message ? String(err.message) : String(err);
        DestinationHost.completeUpload(
          call.callId,
          JSON.stringify({ ok: false, error: msg }),
        );
      }
    })();
  }
}

(async () => {
  try {
    const results = await Extensions.activate(hostApi);
    const normalized = Array.isArray(results)
      ? results.map((r) => ({
          id: String(r.id ?? ""),
          version: r.version != null ? String(r.version) : null,
          ok: Boolean(r.ok),
          error:
            r.error == null
              ? null
              : typeof r.error === "string"
                ? r.error
                : r.error.message != null
                  ? String(r.error.message)
                  : String(r.error),
        }))
      : [];
    DestinationHost.reportActivations(JSON.stringify(normalized));
  } catch (err) {
    const msg = err && err.message ? String(err.message) : String(err);
    DestinationHost.reportActivations(
      JSON.stringify([{ id: "host", ok: false, error: msg }]),
    );
  }
  DestinationHost.ready();
  await runUploadLoop();
})();
