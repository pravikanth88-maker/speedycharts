// Indicators computed from other indicators.
import type { IndicatorSpec } from "@speedycharts/chart";

/** An indicator on the chart, with every parameter and colour filled in. */
export interface ActiveIndicator {
  id: number;
  spec: FullSpec;
}

export type FullSpec = Required<Omit<IndicatorSpec, "on" | "formula" | "scale">> & Pick<IndicatorSpec, "on" | "formula" | "scale">;

const sameNumbers = (a: number[] = [], b: number[] = []) => a.length === b.length && a.every((v, i) => v === b[i]);
/** Whether `a` is computed from `source`. */
const isOn = (a: ActiveIndicator, source: ActiveIndicator) => a.spec.on?.kind === source.spec.kind && !source.spec.on && sameNumbers(a.spec.on.params, source.spec.params);

/** `next` in place of the indicator with its id; those computed from it follow its parameters. */
export function replaceIndicator(items: ActiveIndicator[], next: ActiveIndicator): ActiveIndicator[] {
  const old = items.find((a) => a.id === next.id);
  return items.map((a) => {
    if (a.id === next.id) return next;
    if (old && isOn(a, old) && !next.spec.on) return { ...a, spec: { ...a.spec, on: { ...a.spec.on!, params: next.spec.params } } };
    return a;
  });
}
