import { useEffect, useMemo, useState } from "react";
import type { MetaPreview } from "../types/stremio";
import { optimizeImageUrl } from "../utils/imageUrl";

const SLIDE_INTERVAL_MS = 12000;

interface AmbientScreensaverProps {
  active: boolean;
  items: MetaPreview[];
  onDismiss: () => void;
}

function formatClock(now: Date): string {
  return now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

export function AmbientScreensaver({
  active,
  items,
  onDismiss,
}: AmbientScreensaverProps) {
  const [slideIndex, setSlideIndex] = useState(0);
  const [clockText, setClockText] = useState(() => formatClock(new Date()));
  const [visible, setVisible] = useState(false);

  const slides = useMemo(
    () =>
      items
        .map((item) => ({
          id: `${item.type}:${item.id}`,
          title: item.name,
          subtitle: [item.releaseInfo, item.genres.slice(0, 2).join(" · ")]
            .filter(Boolean)
            .join("  •  "),
          backdropUrl: optimizeImageUrl(
            item.background ?? item.banner ?? item.poster,
            "backdrop"
          ),
        }))
        .filter((s) => Boolean(s.backdropUrl)),
    [items]
  );

  // Smooth fade-in after mount
  useEffect(() => {
    if (!active) {
      setVisible(false);
      return;
    }
    const raf = window.requestAnimationFrame(() => setVisible(true));
    return () => window.cancelAnimationFrame(raf);
  }, [active]);

  // Cycle slides every 12s while active
  useEffect(() => {
    if (!active || slides.length <= 1) return;
    const timer = window.setInterval(() => {
      setSlideIndex((prev) => (prev + 1) % slides.length);
    }, SLIDE_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [active, slides.length]);

  // Update clock every 15s while active
  useEffect(() => {
    if (!active) return;
    setClockText(formatClock(new Date()));
    const timer = window.setInterval(() => {
      setClockText(formatClock(new Date()));
    }, 15000);
    return () => window.clearInterval(timer);
  }, [active]);

  // Dismiss immediately on any keypress, pointer click, mouse movement, or gamepad button
  useEffect(() => {
    if (!active) return;
    const armedAt = performance.now() + 250;
    const handleWake = (event: Event) => {
      if (performance.now() < armedAt) return;
      if (event.type === "keydown") {
        event.preventDefault();
        event.stopPropagation();
      }
      onDismiss();
    };

    window.addEventListener("keydown", handleWake, true);
    window.addEventListener("pointerdown", handleWake, true);
    window.addEventListener("pointermove", handleWake, true);
    window.addEventListener("wheel", handleWake, { capture: true, passive: true });

    let rafId = 0;
    const pollGamepad = () => {
      const pads = navigator.getGamepads?.() ?? [];
      for (const pad of pads) {
        if (!pad) continue;
        const pressed = pad.buttons.some((b) => b.pressed);
        const moved = pad.axes.some((a) => Math.abs(a) > 0.5);
        if ((pressed || moved) && performance.now() >= armedAt) {
          onDismiss();
          return;
        }
      }
      rafId = window.requestAnimationFrame(pollGamepad);
    };
    rafId = window.requestAnimationFrame(pollGamepad);

    return () => {
      window.removeEventListener("keydown", handleWake, true);
      window.removeEventListener("pointerdown", handleWake, true);
      window.removeEventListener("pointermove", handleWake, true);
      window.removeEventListener("wheel", handleWake, true);
      window.cancelAnimationFrame(rafId);
    };
  }, [active, onDismiss]);

  if (!active || slides.length === 0) return null;

  const current = slides[slideIndex % slides.length];

  return (
    <div
      aria-label="Ambient Screensaver"
      className={`fixed inset-0 z-[70] cursor-none overflow-hidden bg-[#08090C] transition-opacity duration-700 ${
        visible ? "opacity-100" : "opacity-0"
      }`}
    >
      {current.backdropUrl && (
        <img
          key={current.id}
          src={current.backdropUrl}
          alt={current.title}
          decoding="async"
          className="hero-ken-burns absolute inset-0 h-full w-full object-cover opacity-80"
        />
      )}

      <div className="pointer-events-none absolute inset-0 bg-gradient-to-t from-[#08090C] via-[#08090C]/25 to-black/30" />
      <div className="pointer-events-none absolute inset-0 bg-gradient-to-r from-[#08090C]/80 via-transparent to-transparent" />

      <div className="pointer-events-none absolute bottom-12 left-12 max-w-xl">
        <p className="font-mono text-4xl font-light tracking-tight text-white/95 drop-shadow">
          {clockText}
        </p>
        <p className="mt-3 text-xl font-semibold tracking-tight text-white drop-shadow">
          {current.title}
        </p>
        {current.subtitle && (
          <p className="mt-1 text-xs font-medium text-white/65">{current.subtitle}</p>
        )}
      </div>
    </div>
  );
}

export default AmbientScreensaver;
