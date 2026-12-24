import { useEffect, type DependencyList } from "react";

/**
 * Runs `look` now, then again `ms` after each end, while the window is visible.
 * `current` says whether its answer is still wanted.
 */
export function useEvery(
  look: (current: () => boolean) => Promise<void>,
  ms: number,
  deps: DependencyList,
) {
  useEffect(() => {
    let wanted = true;
    let timer: ReturnType<typeof setTimeout>;
    const turn = async () => {
      if (!document.hidden) await look(() => wanted);
      if (wanted) timer = setTimeout(() => void turn(), ms);
    };
    void turn();
    return () => {
      wanted = false;
      clearTimeout(timer);
    };
    // The caller lists what `look` reads.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
}
