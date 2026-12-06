import { useEffect, type RefObject } from "react";

type Direction = "up" | "down" | "left" | "right";

interface UseSpatialNavOptions {
  enabled: boolean;
  containerRef?: RefObject<HTMLElement | null>;
  onEscape?: () => void;
}

const FOCUSABLE_SELECTOR = '[data-focusable="true"]';
const GAMEPAD_REPEAT_MS = 180;
const STICK_DEADZONE = 0.55;

function isTypingTarget(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el) return false;
  return (
    el.tagName === "INPUT" ||
    el.tagName === "TEXTAREA" ||
    el.tagName === "SELECT" ||
    el.isContentEditable
  );
}

function getVisibleFocusables(root: ParentNode): HTMLElement[] {
  const nodes = Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
  return nodes.filter((el) => {
    if (el.hasAttribute("disabled") || el.getAttribute("aria-disabled") === "true") {
      return false;
    }
    const rect = el.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  });
}

function findNextFocusable(
  current: HTMLElement,
  candidates: HTMLElement[],
  dir: Direction
): HTMLElement | null {
  const cur = current.getBoundingClientRect();
  const curCx = cur.left + cur.width * 0.5;
  const curCy = cur.top + cur.height * 0.5;

  let best: HTMLElement | null = null;
  let bestScore = Number.POSITIVE_INFINITY;

  for (const el of candidates) {
    if (el === current) continue;
    const r = el.getBoundingClientRect();
    const cx = r.left + r.width * 0.5;
    const cy = r.top + r.height * 0.5;
    const dx = cx - curCx;
    const dy = cy - curCy;

    let primary = 0;
    let ortho = 0;

    if (dir === "right") {
      if (dx <= 6) continue;
      primary = dx;
      ortho = Math.abs(dy);
    } else if (dir === "left") {
      if (dx >= -6) continue;
      primary = -dx;
      ortho = Math.abs(dy);
    } else if (dir === "down") {
      if (dy <= 6) continue;
      primary = dy;
      ortho = Math.abs(dx);
    } else {
      if (dy >= -6) continue;
      primary = -dy;
      ortho = Math.abs(dx);
    }

    // Strongly favor staying within the same horizontal shelf for left/right,
    // and nearest aligned column when moving up/down between shelves.
    const orthoWeight = dir === "left" || dir === "right" ? 3.2 : 1.6;
    const score = primary + ortho * orthoWeight;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }

  return best;
}

function focusElementSmooth(el: HTMLElement) {
  el.focus({ preventScroll: true });
  el.scrollIntoView({ behavior: "smooth", block: "nearest", inline: "center" });
}

/**
 * Living-room directional focus engine supporting Arrow keys + Enter + Escape
 * and optional Web Gamepad API D-pad/A/B polling only when a controller is connected.
 */
export function useSpatialNav({ enabled, containerRef, onEscape }: UseSpatialNavOptions) {
  useEffect(() => {
    if (!enabled) return;

    const moveDirection = (dir: Direction): boolean => {
      const root: ParentNode = containerRef?.current ?? document;
      const focusables = getVisibleFocusables(root);
      if (focusables.length === 0) return false;

      const active = document.activeElement as HTMLElement | null;
      const current =
        active && focusables.includes(active)
          ? active
          : active?.closest<HTMLElement>(FOCUSABLE_SELECTOR) ?? null;

      if (!current || !focusables.includes(current)) {
        focusElementSmooth(focusables[0]);
        return true;
      }

      const next = findNextFocusable(current, focusables, dir);
      if (next) {
        focusElementSmooth(next);
        return true;
      }
      return false;
    };

    const activateFocused = () => {
      const active = document.activeElement as HTMLElement | null;
      if (active?.matches(FOCUSABLE_SELECTOR)) {
        active.click();
      }
    };

    const isContainerVisible = () => {
      const container = containerRef?.current;
      return !container || container.getClientRects().length > 0;
    };

    const hasExternalModal = () => {
      const modal = document.querySelector('[aria-modal="true"]');
      if (!modal) return false;
      const container = containerRef?.current;
      return !container || !container.contains(modal);
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (!isContainerVisible() || hasExternalModal()) return;
      if (isTypingTarget(event.target)) return;
      if (event.metaKey || event.ctrlKey || event.altKey) return;

      switch (event.key) {
        case "ArrowRight":
          if (moveDirection("right")) event.preventDefault();
          break;
        case "ArrowLeft":
          if (moveDirection("left")) event.preventDefault();
          break;
        case "ArrowDown":
          if (moveDirection("down")) event.preventDefault();
          break;
        case "ArrowUp":
          if (moveDirection("up")) event.preventDefault();
          break;
        case "Enter": {
          const active = document.activeElement as HTMLElement | null;
          if (
            active &&
            active.matches(FOCUSABLE_SELECTOR) &&
            active.tagName !== "BUTTON" &&
            active.tagName !== "A"
          ) {
            event.preventDefault();
            active.click();
          }
          break;
        }
        case "Escape":
          if (onEscape) {
            event.preventDefault();
            event.stopPropagation();
            onEscape();
          }
          break;
      }
    };

    window.addEventListener("keydown", onKeyDown);

    // Optional Gamepad API polling: active ONLY while a controller is connected.
    let gamepadRaf: number | null = null;
    let lastActionAt = 0;

    const pollGamepad = (now: number) => {
      const pads = navigator.getGamepads?.() ?? [];
      const activePad = pads.find((p) => p !== null && p.connected);
      if (!activePad) {
        gamepadRaf = null;
        return;
      }

      if (isContainerVisible() && !hasExternalModal() && now - lastActionAt >= GAMEPAD_REPEAT_MS) {
        const up = activePad.buttons[12]?.pressed || (activePad.axes[1] ?? 0) < -STICK_DEADZONE;
        const down = activePad.buttons[13]?.pressed || (activePad.axes[1] ?? 0) > STICK_DEADZONE;
        const left = activePad.buttons[14]?.pressed || (activePad.axes[0] ?? 0) < -STICK_DEADZONE;
        const right = activePad.buttons[15]?.pressed || (activePad.axes[0] ?? 0) > STICK_DEADZONE;
        const confirm = activePad.buttons[0]?.pressed;
        const back = activePad.buttons[1]?.pressed;

        if (up) {
          moveDirection("up");
          lastActionAt = now;
        } else if (down) {
          moveDirection("down");
          lastActionAt = now;
        } else if (left) {
          moveDirection("left");
          lastActionAt = now;
        } else if (right) {
          moveDirection("right");
          lastActionAt = now;
        } else if (confirm) {
          activateFocused();
          lastActionAt = now;
        } else if (back && onEscape) {
          onEscape();
          lastActionAt = now;
        }
      }

      gamepadRaf = window.requestAnimationFrame(pollGamepad);
    };

    const startPollingIfConnected = () => {
      if (gamepadRaf !== null) return;
      const pads = navigator.getGamepads?.() ?? [];
      if (pads.some((p) => p !== null && p.connected)) {
        gamepadRaf = window.requestAnimationFrame(pollGamepad);
      }
    };

    const onGamepadConnected = () => startPollingIfConnected();
    const onGamepadDisconnected = () => {
      const pads = navigator.getGamepads?.() ?? [];
      if (!pads.some((p) => p !== null && p.connected) && gamepadRaf !== null) {
        window.cancelAnimationFrame(gamepadRaf);
        gamepadRaf = null;
      }
    };

    window.addEventListener("gamepadconnected", onGamepadConnected);
    window.addEventListener("gamepaddisconnected", onGamepadDisconnected);
    startPollingIfConnected();

    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("gamepadconnected", onGamepadConnected);
      window.removeEventListener("gamepaddisconnected", onGamepadDisconnected);
      if (gamepadRaf !== null) {
        window.cancelAnimationFrame(gamepadRaf);
      }
    };
  }, [containerRef, enabled, onEscape]);
}
