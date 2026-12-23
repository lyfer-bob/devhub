import { z } from 'zod';

// API Collection. Collections live on disk as YAML; these are the wire shapes.

export const HTTP_METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'] as const;
export const HttpMethod = z.enum(HTTP_METHODS);
export type HttpMethod = z.infer<typeof HttpMethod>;

export const KV = z.object({
  key: z.string(),
  value: z.string(),
  enabled: z.boolean().default(true),
  description: z.string().optional(),
});
export type KV = z.infer<typeof KV>;

export const MultipartField = KV.extend({
  type: z.enum(['text', 'file']).default('text'),
  /** For type=file: absolute path of the file on this machine. */
  src: z.string().optional(),
});
export type MultipartField = z.infer<typeof MultipartField>;

export const Body = z.discriminatedUnion('mode', [
  z.object({ mode: z.literal('none') }),
  z.object({ mode: z.literal('json'), text: z.string() }),
  z.object({ mode: z.literal('raw'), text: z.string(), contentType: z.string().optional() }),
  z.object({ mode: z.literal('form'), fields: z.array(KV) }),
  z.object({ mode: z.literal('multipart'), fields: z.array(MultipartField) }),
]);
export type Body = z.infer<typeof Body>;

export const Auth = z.discriminatedUnion('type', [
  z.object({ type: z.literal('inherit') }),
  z.object({ type: z.literal('none') }),
  z.object({ type: z.literal('bearer'), token: z.string() }),
  z.object({ type: z.literal('basic'), username: z.string(), password: z.string() }),
  z.object({
    type: z.literal('apikey'),
    key: z.string(),
    value: z.string(),
    in: z.enum(['header', 'query']).default('header'),
  }),
]);
export type Auth = z.infer<typeof Auth>;
/** Imported Postman scripts are kept so export round-trips; they are never executed (yet). */
export const Scripts = z.object({ preRequest: z.string().optional(), test: z.string().optional() });

export const ApiRequest = z.object({
  name: z.string().min(1).max(200),
  method: HttpMethod,
  url: z.string().max(20_000),
  params: z.array(KV).default([]),
  headers: z.array(KV).default([]),
  body: Body.default({ mode: 'none' }),
  auth: Auth.default({ type: 'inherit' }),
  scripts: Scripts.default({}),
  docs: z.string().optional(),
});
export type ApiRequest = z.infer<typeof ApiRequest>;

export type TreeNode =
  | { kind: 'folder'; id: string; name: string; children: TreeNode[] }
  | { kind: 'request'; id: string; name: string; method: HttpMethod; url?: string };
export const TreeNode: z.ZodType<TreeNode> = z.lazy(() =>
  z.union([
    z.object({
      kind: z.literal('folder'),
      id: z.string(),
      name: z.string(),
      children: z.array(TreeNode),
    }),
    z.object({
      kind: z.literal('request'),
      id: z.string(),
      name: z.string(),
      method: HttpMethod,
      /** The URL as written, for search. */
      url: z.string().default(''),
    }),
  ]),
);

/** Folder or collection settings (collection.yaml / folder.yaml). */
export const FolderSettings = z.object({
  name: z.string().min(1).max(200),
  auth: Auth.default({ type: 'none' }),
  variables: z.array(KV).default([]),
  scripts: Scripts.default({}),
  docs: z.string().optional(),
});
export type FolderSettings = z.infer<typeof FolderSettings>;

/** An environment variable. A secret's value lives in the keychain and is never sent to the UI. */
export const EnvVar = z.object({
  key: z.string().min(1).max(200),
  value: z.string().default(''),
  enabled: z.boolean().default(true),
  secret: z.boolean().default(false),
  /** Output only: whether a secret has a value in the keychain. */
  isSet: z.boolean().optional(),
});
export type EnvVar = z.infer<typeof EnvVar>;

export const Environment = z.object({
  name: z.string().min(1).max(100),
  variables: z.array(EnvVar).default([]),
});
export type Environment = z.infer<typeof Environment>;

export const CollectionSummary = z.object({
  id: z.number().int(),
  name: z.string(),
  path: z.string(),
  addedAt: z.string(),
  /** Made by DevHub in its own folder: "delete with files" is allowed. */
  managed: z.boolean().optional(),
});
export type CollectionSummary = z.infer<typeof CollectionSummary>;

export const CollectionTree = z.object({
  id: z.number().int(),
  name: z.string(),
  path: z.string(),
  settings: FolderSettings,
  children: z.array(TreeNode),
  environments: z.array(Environment),
});
export type CollectionTree = z.infer<typeof CollectionTree>;

export const Globals = z.object({ variables: z.array(EnvVar).default([]) });
export type Globals = z.infer<typeof Globals>;

export const SendBody = z.object({
  collectionId: z.number().int().nullable().default(null),
  /** The saved request this draft belongs to, for auth/variable inheritance. */
  requestId: z.string().nullable().default(null),
  environment: z.string().nullable().default(null),
  request: ApiRequest,
});
export type SendBody = z.infer<typeof SendBody>;

export const Timing = z.object({
  dns: z.number(),
  connect: z.number(),
  tls: z.number(),
  ttfb: z.number(),
  download: z.number(),
  total: z.number(),
});
export type Timing = z.infer<typeof Timing>;

export const Cookie = z.object({
  name: z.string(),
  value: z.string(),
  domain: z.string().optional(),
  path: z.string().optional(),
  expires: z.string().optional(),
  httpOnly: z.boolean(),
  secure: z.boolean(),
  sameSite: z.string().optional(),
});
export type Cookie = z.infer<typeof Cookie>;

/** One `pm.test(...)` result from a Postman script run in the sandbox. */
export const TestResult = z.object({
  name: z.string(),
  passed: z.boolean(),
  error: z.string().optional(),
  skipped: z.boolean().optional(),
});
export type TestResult = z.infer<typeof TestResult>;

/** Present only when a pre-request or test script ran. Values are masked like the rest. */
const ScriptRun = {
  tests: z.array(TestResult).optional(),
  logs: z.array(z.string()).optional(),
  scriptErrors: z.array(z.string()).optional(),
};

export const SendResult = z.object({
  ok: z.literal(true),
  status: z.number().int(),
  statusText: z.string(),
  /** Final URL after redirects, with secret values masked. */
  url: z.string(),
  redirects: z.number().int(),
  headers: z.array(z.tuple([z.string(), z.string()])),
  cookies: z.array(Cookie),
  contentType: z.string(),
  size: z.number().int(),
  /** UTF-8 text when the body looks like text, else base64. */
  text: z.string().nullable(),
  base64: z.string().nullable(),
  truncated: z.boolean(),
  timing: Timing,
  historyId: z.number().int().nullable(),
  ...ScriptRun,
});
export type SendResult = z.infer<typeof SendResult>;

export const SendError = z.object({
  ok: z.literal(false),
  error: z.string(),
  code: z.string().optional(),
  timing: Timing.optional(),
  historyId: z.number().int().nullable(),
  ...ScriptRun,
});
export type SendError = z.infer<typeof SendError>;
export const SendResponse = z.discriminatedUnion('ok', [SendResult, SendError]);
export type SendResponse = z.infer<typeof SendResponse>;

export const HistoryEntry = z.object({
  id: z.number().int(),
  at: z.string(),
  method: z.string(),
  /** Unresolved URL ({{vars}} kept), sensitive query values masked. */
  url: z.string(),
  status: z.number().int().nullable(),
  error: z.string().nullable(),
  timeMs: z.number().nullable(),
  size: z.number().int().nullable(),
  collectionId: z.number().int().nullable(),
  requestId: z.string().nullable(),
});
export type HistoryEntry = z.infer<typeof HistoryEntry>;
export const HistoryDetail = HistoryEntry.extend({ request: ApiRequest });
export type HistoryDetail = z.infer<typeof HistoryDetail>;
