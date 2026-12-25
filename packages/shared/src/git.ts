import { z } from 'zod';

export const Repo = z.object({
  id: z.number().int(),
  path: z.string(),
  name: z.string(),
  addedAt: z.string(),
});
export type Repo = z.infer<typeof Repo>;

/** A `git clone` that is running. */
export const CloneJob = z.object({
  name: z.string(),
  percent: z.number().nullable(),
  /** git's own words, e.g. "Receiving objects"; empty while connecting. */
  step: z.string(),
});
export type CloneJob = z.infer<typeof CloneJob>;
export const RepoList = z.array(Repo);
/** Compact log row: [sha, parents, author, authorTime (unix s), subject]. Keeps 50k-commit pages small. */
export const LogCommit = z.tuple([
  z.string(),
  z.array(z.string()),
  z.string(),
  z.number(),
  z.string(),
]);
export type LogCommit = z.infer<typeof LogCommit>;

export const LogPage = z.object({
  /** Changes whenever the core rebuilds its log cache (new commits, ref moves). */
  gen: z.number().int(),
  skip: z.number().int(),
  commits: z.array(LogCommit),
  /** True when this page reaches the end of history. */
  done: z.boolean(),
});
export type LogPage = z.infer<typeof LogPage>;

export const RefKind = z.enum(['head', 'remote', 'tag']);
export type RefKind = z.infer<typeof RefKind>;

export const GitRef = z.object({
  /** Short name, e.g. `main`, `origin/main`, `v1.4.0`. */
  name: z.string(),
  kind: RefKind,
  /** Commit the ref points to (tags peeled). */
  sha: z.string(),
  current: z.boolean(),
  upstream: z.string().nullable(),
  ahead: z.number().int().nullable(),
  behind: z.number().int().nullable(),
  upstreamGone: z.boolean(),
  /** Local branch fully merged into the default branch. */
  merged: z.boolean(),
  /** Committer date of the tip, unix seconds. */
  date: z.number(),
});
export type GitRef = z.infer<typeof GitRef>;

export const RefsResponse = z.object({
  refs: z.array(GitRef),
  head: z.string().nullable(),
  /** Branch HEAD points to, null when detached. */
  headBranch: z.string().nullable(),
  defaultBranch: z.string().nullable(),
});
export type RefsResponse = z.infer<typeof RefsResponse>;

export const FileStatus = z.enum(['A', 'M', 'D', 'R', 'C', 'T', 'U', 'X']);
export type FileStatus = z.infer<typeof FileStatus>;

export const FileChange = z.object({
  status: FileStatus,
  path: z.string(),
  oldPath: z.string().nullable(),
  /** null for binary files. */
  added: z.number().int().nullable(),
  deleted: z.number().int().nullable(),
});
export type FileChange = z.infer<typeof FileChange>;

export const CommitDetail = z.object({
  sha: z.string(),
  parents: z.array(z.string()),
  author: z.string(),
  authorEmail: z.string(),
  authorTime: z.number(),
  committer: z.string(),
  committerTime: z.number(),
  message: z.string(),
  /** Diffs are against this commit (first parent), null for a root commit. */
  base: z.string().nullable(),
  files: z.array(FileChange),
  filesTruncated: z.boolean(),
});
export type CommitDetail = z.infer<typeof CommitDetail>;

export const BlobSide = z.object({
  text: z.string().nullable(),
  binary: z.boolean(),
  tooLarge: z.boolean(),
  size: z.number().int(),
});
export const FilePair = z.object({ old: BlobSide, new: BlobSide });
export type FilePair = z.infer<typeof FilePair>;

export const CompareResult = z.object({
  base: z.string(),
  head: z.string(),
  mergeBase: z.string().nullable(),
  /** Commits on head that are not on base. */
  commits: z.array(LogCommit),
  /** How many commits base has that head does not. */
  behind: z.number().int(),
  files: z.array(FileChange),
  truncated: z.boolean(),
});
export type CompareResult = z.infer<typeof CompareResult>;

export const FileHistoryEntry = z.object({ commit: LogCommit, path: z.string() });
export const FileHistory = z.array(FileHistoryEntry);
export type FileHistoryEntry = z.infer<typeof FileHistoryEntry>;

export const BlameCommit = z.object({ author: z.string(), time: z.number(), summary: z.string() });
export const BlameResult = z.object({
  commits: z.record(z.string(), BlameCommit),
  /** One entry per line: [sha, original line number, text]. */
  lines: z.array(z.tuple([z.string(), z.number().int(), z.string()])),
  tooLarge: z.boolean(),
});
export type BlameResult = z.infer<typeof BlameResult>;

export const TreeResponse = z.object({ paths: z.array(z.string()), truncated: z.boolean() });

export const SearchField = z.enum(['message', 'author', 'sha', 'path']);
export type SearchField = z.infer<typeof SearchField>;
export const SearchResult = z.object({ commits: z.array(LogCommit), truncated: z.boolean() });
export type SearchResult = z.infer<typeof SearchResult>;
