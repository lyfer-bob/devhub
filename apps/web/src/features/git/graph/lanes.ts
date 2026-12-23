/**
 * Commit graph lane layout ("active lanes", the gitk/GitKraken approach).
 * Input arrives in topo order (children before parents), page by page; layout is incremental.
 *
 * Each row is drawn on its own from `segs`, a flat list of quadruples [half, from, to, color]:
 *   half 0 = top half:    lane `from` at the row's top edge  → lane `to` at the row's middle
 *   half 1 = bottom half: lane `from` at the row's middle    → lane `to` at the row's bottom edge
 * A lane that passes by a row gets one top + one bottom segment on the same lane.
 */
export interface GraphRow {
  lane: number;
  color: number;
  /** More than one parent. */
  merge: boolean;
  segs: number[];
}

export interface LayoutCommit {
  sha: string;
  parents: string[];
}

export const TOP = 0;
export const BOTTOM = 1;

export class LaneLayout {
  /** lanes[i] = sha of the commit lane i is waiting for (null = free slot). */
  private lanes: (string | null)[] = [];
  private colors: number[] = [];
  private nextColor = 0;
  maxLanes = 0;

  constructor(private readonly paletteSize = 8) {}

  private open(sha: string, at?: number): number {
    let i = at ?? this.lanes.indexOf(null);
    if (i === -1) i = this.lanes.length;
    this.lanes[i] = sha;
    this.colors[i] = this.nextColor++ % this.paletteSize;
    return i;
  }

  push(commits: LayoutCommit[]): GraphRow[] {
    const out: GraphRow[] = [];
    for (const c of commits) {
      const before = this.lanes.slice();
      const beforeColors = this.colors.slice();
      let lane = this.lanes.indexOf(c.sha);
      const isTip = lane === -1;
      if (isTip) lane = this.open(c.sha);
      const color = this.colors[lane]!;
      const segs: number[] = [];

      // Top half: lanes coming in from the row above.
      for (let j = 0; j < before.length; j++) {
        const s = before[j];
        if (s == null) continue;
        if (s === c.sha) {
          segs.push(TOP, j, lane, beforeColors[j]!);
          if (j !== lane) this.lanes[j] = null; // converged into this commit
        } else {
          segs.push(TOP, j, j, beforeColors[j]!);
        }
      }

      // This commit's lane continues to its first parent.
      const [first, ...others] = c.parents;
      this.lanes[lane] = first ?? null;

      // Extra parents (merges): join an existing lane waiting for that parent, or open one.
      const mergeTargets: number[] = [];
      for (const p of others) {
        let k = this.lanes.indexOf(p);
        if (k === -1) k = this.open(p);
        mergeTargets.push(k);
      }

      // Bottom half: every live lane continues down.
      for (let j = 0; j < this.lanes.length; j++) {
        if (this.lanes[j] == null) continue;
        if (j === lane) segs.push(BOTTOM, lane, lane, color);
        else if (mergeTargets.includes(j)) segs.push(BOTTOM, lane, j, this.colors[j]!);
        else if (before[j] != null) segs.push(BOTTOM, j, j, this.colors[j]!);
      }
      // A merge into a lane that was already passing by also needs the node → lane curve.
      for (const k of mergeTargets) {
        if (before[k] != null && before[k] !== c.sha) segs.push(BOTTOM, lane, k, this.colors[k]!);
      }

      while (this.lanes.length && this.lanes[this.lanes.length - 1] == null) {
        this.lanes.pop();
        this.colors.pop();
      }
      this.maxLanes = Math.max(this.maxLanes, before.length, this.lanes.length, lane + 1);
      out.push({ lane, color, merge: c.parents.length > 1, segs });
    }
    return out;
  }
}
