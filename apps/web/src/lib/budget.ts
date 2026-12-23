/**
 * Time limit (ms) for a unit test. Shared CI runners are several times slower than a developer's
 * machine and vary from run to run, so there the limit only catches a real blow-up (5x). The exact
 * budget applies to local runs.
 */
export const budget = (ms: number) => (process.env.CI ? ms * 5 : ms);
