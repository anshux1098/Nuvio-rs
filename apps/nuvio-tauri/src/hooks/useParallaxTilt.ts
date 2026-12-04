import { useCallback, useEffect, useRef } from "react";

const MAX_TILT_DEG = 6;

/**
 * Zero-rerender tvOS 3D parallax tilt + glare controller.
 * Mutates CSS custom properties (`--rx`, `--ry`, `--gx`, `--gy`) inside `requestAnimationFrame`
 * directly on the target DOM element—never triggers React state updates on pointer move.
 */
export function useParallaxTilt<T extends HTMLElement>() {
  const cardRef = useRef<T | null>(null);
  const rafRef = useRef<number | null>(null);
  const reducedMotionRef = useRef<boolean>(false);
  const pendingRef = useRef<{ rx: number; ry: number; gx: number; gy: number } | null>(null);

  useEffect(() => {
    const mq = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    reducedMotionRef.current = Boolean(mq?.matches);
    const onChange = (e: MediaQueryListEvent) => {
      reducedMotionRef.current = e.matches;
    };
    mq?.addEventListener?.("change", onChange);
    return () => {
      mq?.removeEventListener?.("change", onChange);
      if (rafRef.current !== null) {
        window.cancelAnimationFrame(rafRef.current);
      }
    };
  }, []);

  const flush = useCallback(() => {
    rafRef.current = null;
    const el = cardRef.current;
    const next = pendingRef.current;
    if (!el || !next) return;
    el.style.setProperty("--rx", `${next.rx.toFixed(2)}deg`);
    el.style.setProperty("--ry", `${next.ry.toFixed(2)}deg`);
    el.style.setProperty("--gx", `${next.gx.toFixed(1)}%`);
    el.style.setProperty("--gy", `${next.gy.toFixed(1)}%`);
  }, []);

  const onPointerEnter = useCallback(() => {
    const el = cardRef.current;
    if (!el || reducedMotionRef.current) return;
    el.classList.add("is-tilting");
  }, []);

  const onPointerMove = useCallback(
    (e: React.PointerEvent<HTMLElement>) => {
      const el = cardRef.current;
      if (!el || reducedMotionRef.current) return;
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;

      const normX = Math.max(-1, Math.min(1, ((e.clientX - rect.left) / rect.width) * 2 - 1));
      const normY = Math.max(-1, Math.min(1, ((e.clientY - rect.top) / rect.height) * 2 - 1));

      pendingRef.current = {
        rx: -normY * MAX_TILT_DEG,
        ry: normX * MAX_TILT_DEG,
        gx: ((normX + 1) * 0.5) * 100,
        gy: ((normY + 1) * 0.5) * 100,
      };

      if (rafRef.current === null) {
        rafRef.current = window.requestAnimationFrame(flush);
      }
    },
    [flush]
  );

  const onPointerLeave = useCallback(() => {
    if (rafRef.current !== null) {
      window.cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
    pendingRef.current = null;
    const el = cardRef.current;
    if (!el) return;
    el.classList.remove("is-tilting");
    el.style.setProperty("--rx", "0deg");
    el.style.setProperty("--ry", "0deg");
    el.style.setProperty("--gx", "50%");
    el.style.setProperty("--gy", "50%");
  }, []);

  return {
    cardRef,
    onPointerEnter,
    onPointerMove,
    onPointerLeave,
  };
}
