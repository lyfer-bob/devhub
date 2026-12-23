/** Permission modes the SDK knows. The sidecar itself only accepts the safe ones (rule 3). */
export type ClaudePermissionMode =
  'default' | 'acceptEdits' | 'plan' | 'auto' | 'bypassPermissions';
