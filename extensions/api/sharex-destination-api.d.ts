/**
 * ShareX Destination Extension API (v1.0)
 *
 * Built on NSH 0.11 Extension Packages (`docs/dev/extensions.md`).
 * Import only types (`import type { ... } from "../../api/sharex-destination-api"`);
 * type imports are erased at build time.
 */

export type DestinationCategory = "image" | "text" | "file" | "url_shortener";

export type FieldKind = "text" | "secret" | "boolean" | "number" | "select";

export interface DestinationField {
  /** Key in the instance's JSON settings object. */
  key: string;
  /** Human-readable label shown in Destination Settings. */
  label: string;
  /** Input widget kind. `"secret"` values are sealed in ShareX's OS keyring. */
  kind: FieldKind;
  /** Default value when a new instance is created. */
  defaultValue?: string | boolean | number;
  /** Whether a non-empty value is required before uploading. */
  required?: boolean;
  /** Optional placeholder or help text. */
  placeholder?: string;
  /** Options when `kind === "select"`. */
  options?: { value: string; label: string }[];
}

export interface FileHandle {
  /** Opaque handle passed to `host.http.uploadFile(...)` so bytes stream directly in Rust. */
  readonly id: string;
  readonly fileName: string;
  readonly mimeType: string;
  readonly byteLength: number;
  /** Populated for small UTF-8 text uploads (<= 1 MiB). */
  readonly textContent?: string;
}

export interface UploadContext {
  readonly instanceId: string;
  readonly instanceName: string;
  readonly file: FileHandle;
  /** Non-secret settings from `DestinationInstance.settings`. */
  readonly settings: Record<string, unknown>;
  /** Secret settings resolved from ShareX's OS keyring (`SecretStore`) for this instance only. */
  readonly secrets: Record<string, string>;
}

export interface UploadOutcome {
  ok: boolean;
  url?: string;
  thumbnailUrl?: string;
  deletionUrl?: string;
  shortenedUrl?: string;
  response?: string;
  error?: string;
}

export interface HttpUploadOptions {
  url: string;
  method?: "POST" | "PUT" | "PATCH";
  headers?: Record<string, string>;
  /** Multipart form field name for the file (e.g. `"files[]"` or `"file"`). If omitted, streams raw file bytes. */
  multipartField?: string;
  /** Extra multipart form fields alongside the file. */
  formFields?: Record<string, string>;
  /** Opaque handle from `ctx.file.id`. */
  fileHandleId: string;
}

export interface HttpRequestOptions {
  url: string;
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  headers?: Record<string, string>;
  body?: string;
  contentType?: string;
}

export interface HttpResponse {
  status: number;
  body: string;
  headers: Record<string, string>;
}

export interface DestinationProviderSpec {
  /** Stable reverse-DNS provider ID (e.g. `"com.getsharex.dest.uguu"`). */
  id: string;
  /** Display name shown in Destination Catalog and My Destinations. */
  name: string;
  /** Optional short description. */
  description?: string;
  /** Categories this destination supports. */
  categories: DestinationCategory[];
  /** Declarative settings schema rendered natively in Destination Settings. */
  fields: DestinationField[];
  /** Called by ShareX when uploading a file, image, or text to an instance of this destination. */
  upload(ctx: UploadContext): Promise<UploadOutcome>;
}

export interface ShareXDestinationHostApi {
  readonly apiVersion: "1.0";
  /** Registers a destination provider. Returns a disposer suitable for returning from `activate`. */
  registerDestination(spec: DestinationProviderSpec): () => void;
  /** Native Rust HTTP helpers (respect ShareX proxy, TLS, progress, and zero-copy file streaming). */
  readonly http: {
    uploadFile(options: HttpUploadOptions): Promise<HttpResponse>;
    request(options: HttpRequestOptions): Promise<HttpResponse>;
  };
}
