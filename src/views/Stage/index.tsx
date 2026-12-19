import { useMeasure } from "@uidotdev/usehooks";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  set_stage_size,
  player_create_canvas,
  mouse_move,
  mouse_move_delta,
  mouse_down,
  mouse_up,
  right_mouse_down,
  right_mouse_up,
  key_down,
  key_up,
  release_all_keys,
  sync_modifiers,
  wants_pointer_lock,
  player_set_picking_mode,
  player_get_sprite_at,
  player_set_debug_selected_channel,
  is_sprite_editable_field,
  field_set_caret_at,
  field_drag_extend_to,
  field_select_word_at,
  field_select_line_at,
  is_field_focused,
  get_focused_field_selected_text,
  delete_focused_field_selection,
  field_select_all,
  paste_text_into_focused_field,
  set_clipboard_mirror,
  ime_composition_start,
  ime_composition_update,
  ime_composition_end,
  set_renderer_backend,
  sprite_text_entry_rect,
  text_entry_sprite_at,
  focused_text_entry_rect,
} from "vm-rust";
import { diffProxyValue, ProxyKey, TEXT_PROXY_SENTINEL } from "./textProxy";

// The modifier keys as the browser reports them on an input event. A key
// released while another window has the focus (the print dialog Ctrl+P
// opens, a file dialog, another app) sends no keyup here, so the VM would
// read it as held until pressed again; every event carries the real state.
type ModifierEvent = { ctrlKey: boolean; shiftKey: boolean; altKey: boolean; metaKey: boolean };
function syncModifiersFrom(e: ModifierEvent) {
  sync_modifiers(e.ctrlKey, e.shiftKey, e.altKey, e.metaKey);
}
import { useAppDispatch } from "../../store/hooks";
import { channelSelected } from "../../store/uiSlice";

import styles from "./styles.module.css";

const MIN_SCALE = 0.1;
const MAX_SCALE = 10;

// setPointerCapture throws InvalidStateError while the Pointer Lock API owns the
// pointer (FPS aim mode, e.g. Rasterwerks: the first click calls
// requestPointerLock). Capture is also pointless once locked — pointer events
// route to the locked element regardless. So skip it when locked, and keep the
// call best-effort so a capture failure can never abort the rest of the handler
// (the click that follows is what dispatches mouse_down → shooting to the VM).
// The keydown/keyup a touch keyboard sends in place of a real key.
function isPlaceholderKey(e: { key: string; keyCode: number }): boolean {
  return e.keyCode === 229 || e.key === "Unidentified" || e.key === "Process";
}

function safeSetPointerCapture(el: HTMLElement, pointerId: number) {
  if (document.pointerLockElement) return;
  try {
    el.setPointerCapture(pointerId);
  } catch {
    /* non-essential: pointer capture is best-effort */
  }
}

// Snap the CSS scale so that (cssScale × devicePixelRatio) is an integer,
// guaranteeing one physical-pixel-wide columns/rows per canvas pixel.
// At 125% Windows DPI (DPR=1.25), scale=1.0 would give 1.25 physical pixels
// per source pixel, causing pixel-walking. Snapping to round(1.25)/1.25=0.8
// gives 1:1 physical pixel mapping instead.
// Only applied when upscaling (physicalScale >= 1); downscaling is left alone.
// The snap must never produce a scale LARGER than the requested (fit) scale,
// or the stage overflows the viewport. At 150% DPI (DPR=1.5) a fit scale of 1.0
// gives physicalScale=1.5; Math.round(1.5)=2 would snap UP to 2/1.5=1.333 and
// zoom the stage to 133% (too zoomed). Clamp to `scale` so we only ever snap
// DOWN to a crisp value, otherwise fall back to the raw scale (exact fit).
function getEffectiveScale(scale: number): number {
  const dpr = (typeof window !== "undefined" ? window.devicePixelRatio : null) ?? 1;
  const physicalScale = scale * dpr;
  if (physicalScale < 1) return scale;
  return Math.min(Math.round(physicalScale) / dpr, scale);
}

function ZoomSlider({ scale, setScale }: { scale: number; setScale: (scale: number) => void }) {
  return (
    <div className={styles.zoomControl}>
      <input
        className={styles.zoomSlider}
        type="range"
        min="0.5"
        max="2"
        step="0.1"
        value={scale}
        onChange={(e) => setScale(parseFloat(e.target.value))}
        title="Stage zoom"
      />
      <span className={styles.zoomValue}>{Math.round(scale * 100)}%</span>
    </div>
  );
}

type Pt = { x: number; y: number };

function MiniMap({
  stageWidth,
  stageHeight,
  viewportWidth,
  viewportHeight,
  scale,
  pan,
  onPanChange,
}: {
  stageWidth: number;
  stageHeight: number;
  viewportWidth: number;
  viewportHeight: number;
  scale: number;
  pan: Pt;
  onPanChange: (newPan: Pt) => void;
}) {
  const MAX_W = 96;
  const MAX_H = 72;
  const mapScale = Math.min(MAX_W / stageWidth, MAX_H / stageHeight);
  const mapW = stageWidth * mapScale;
  const mapH = stageHeight * mapScale;

  const viewX = -pan.x / scale;
  const viewY = -pan.y / scale;
  const viewW = viewportWidth / scale;
  const viewH = viewportHeight / scale;

  const dragRef = useRef<{ startClient: Pt; startPan: Pt } | null>(null);

  function onDown(e: React.PointerEvent) {
    e.stopPropagation();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragRef.current = {
      startClient: { x: e.clientX, y: e.clientY },
      startPan: pan,
    };
  }
  function onMove(e: React.PointerEvent) {
    if (!dragRef.current) return;
    e.stopPropagation();
    const dx = e.clientX - dragRef.current.startClient.x;
    const dy = e.clientY - dragRef.current.startClient.y;
    onPanChange({
      x: dragRef.current.startPan.x - (dx / mapScale) * scale,
      y: dragRef.current.startPan.y - (dy / mapScale) * scale,
    });
  }
  function onUp(e: React.PointerEvent) {
    if (!dragRef.current) return;
    e.stopPropagation();
    dragRef.current = null;
  }

  // Sizes are passed as CSS custom properties so they survive the
  // `.shockwave div { width: 100% !important }` rule from player.css.
  // The .container .minimap selector in CSS has higher specificity and
  // uses these vars with !important to win the cascade.
  return (
    <div
      className={styles.minimap}
      style={{ '--mw': `${mapW + 8}px`, '--mh': `${mapH + 8}px` } as React.CSSProperties}
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={onUp}
    >
      <div
        className={styles.minimapInner}
        style={{ width: mapW, height: mapH }}
      >
        <div
          className={styles.minimapViewport}
          style={{
            '--vl': `${viewX * mapScale}px`,
            '--vt': `${viewY * mapScale}px`,
            '--vw': `${viewW * mapScale}px`,
            '--vh': `${viewH * mapScale}px`,
          } as React.CSSProperties}
        />
      </div>
    </div>
  );
}

function PanIcon() {
  return (
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M18 11V6a2 2 0 0 0-4 0" />
      <path d="M14 10V4a2 2 0 0 0-4 0v2" />
      <path d="M10 10.5V6a2 2 0 0 0-4 0v8" />
      <path d="M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.83L7 15" />
    </svg>
  );
}

export default function Stage({ showControls, enableGestures }: { showControls?: boolean; enableGestures?: boolean }) {
  const [outerMeasureRef, { width: outerWidth, height: outerHeight }] = useMeasure();
  const [stageMeasureRef, { width: stageWidth, height: stageHeight }] = useMeasure();
  const isStageCanvasCreated = useRef(false);
  const outerRef = useRef<HTMLDivElement | null>(null);
  const stageEl = useRef<HTMLDivElement | null>(null);
  const [scale, setScale] = useState(1);
  const [pan, setPan] = useState<Pt>({ x: 0, y: 0 });
  const [pickingMode, setPickingMode] = useState(false);
  const [panMode, setPanMode] = useState(false);
  // Frontend-driven cursor override. JS keeps authority over the I-beam
  // because the WASM-side draw_cursor runs once per frame and the hover/drag
  // state isn't visible to it; relying on the VM kept losing the I-beam mid-
  // drag whenever the pointer skirted a sprite edge or a frame fired between
  // pointermoves.
  const [textCursor, setTextCursor] = useState(false);
  const hiddenInputRef = useRef<HTMLInputElement | null>(null);
  const dispatch = useAppDispatch();

  const [isMiddlePanning, setIsMiddlePanning] = useState(false);

  const scaleRef = useRef(scale);
  const panRef = useRef(pan);
  const panModeRef = useRef(panMode);
  const effectiveScaleRef = useRef(getEffectiveScale(scale));
  useEffect(() => {
    scaleRef.current = scale;
    effectiveScaleRef.current = getEffectiveScale(scale);
  }, [scale]);
  useEffect(() => { panRef.current = pan; }, [pan]);
  useEffect(() => { panModeRef.current = panMode; }, [panMode]);

  // outer-relative coords keyed by pointerId
  const activePointersRef = useRef<Map<number, Pt>>(new Map());
  // suppresses single-finger canvas events while any multi-touch gesture is winding down
  const suppressCanvasUntilReleaseRef = useRef(false);
  // tracks the in-progress single-finger interaction so we can deliver mouse_up
  // even if the finger lifts outside the canvas rect
  const singleTouchActiveRef = useRef(false);
  // The canvas THIS player locked for mouse-look, or null.
  //
  // Ownership, not "is anything locked": a page can host two DirPlayers — the
  // browser extension and a copy of the standalone polyfill the site embeds
  // itself (hackahobo.info does exactly this). Testing `pointerLockElement`
  // alone makes the idle player mistake the other one's lock for its own, find
  // that its own movie does not want mouse-look, and release it on the next
  // mousemove. Measured there: lock granted, then killed 25-44ms later from
  // `dirplayer-polyfill.js`, on every click, so mouse-look never engaged and
  // the relocking tripped Chrome's request rate limiter.
  const lockedElRef = useRef<Element | null>(null);
  // text-edit drag state: which sprite the press started on, so subsequent
  // pointermoves extend the selection inside that field.
  const textDragRef = useRef<{ spriteId: number } | null>(null);
  // tracks recent clicks on the same editable sprite to detect double / triple
  // clicks for word/line selection.
  const lastClickRef = useRef<{ spriteId: number; t: number; x: number; y: number; count: number } | null>(null);
  // True while an IME composition is in flight on the hidden input. Used to
  // suppress the regular onInput char-by-char dispatch path so we don't double
  // up insertion (compositionend already commits the final string).
  const isComposingRef = useRef(false);
  // On-screen keyboard support for touch input. A tap on a sprite that
  // accepts typed text opens the device keyboard by focusing the hidden input
  // (the "text proxy") when the finger lifts: touchend is the event mobile
  // browsers accept as the user gesture for showing the keyboard, and
  // cancelling it keeps the emulated mousedown that follows a tap from moving
  // focus straight back off the proxy. `pendingTouchEntryRef` carries the
  // tapped sprite from pointerdown to that touchend.
  const pendingTouchEntryRef = useRef(0);
  // True while the proxy is focused for a touch keyboard. Its value is then
  // diffed against `proxyShadowRef` (what was already delivered) instead of
  // being read character by character, see textProxy.ts.
  const touchProxyRef = useRef(false);
  const proxyShadowRef = useRef("");
  const proxyOpenedAtRef = useRef(0);
  const proxySpriteRef = useRef(0);
  const proxyPollRef = useRef<number | null>(null);
  // Hidden input: keys whose key_down onKeyDown sent, and the last keyCode.
  const sentKeysRef = useRef<Set<string>>(new Set());
  const lastKeyCodeRef = useRef(0);
  // single-finger pan (when panMode is on)
  const singlePanRef = useRef<{ startPointer: Pt; startPan: Pt } | null>(null);
  const middlePanRef = useRef<{ startPointer: Pt; startPan: Pt } | null>(null);
  const prevOuterSizeRef = useRef<{ w: number; h: number } | null>(null);
  // False until the user deliberately pans/zooms. While false the stage is kept
  // auto-centered on every resize; after the first interaction we switch to
  // delta-preserve mode so the viewport center stays locked on resize.
  const userHasPannedRef = useRef(false);
  const gestureRef = useRef<{
    initialDist: number;
    initialScale: number;
    initialAnchor: Pt; // canvas-space point under the initial centroid
  } | null>(null);

  const onContainerRef = useCallback(
    (element: HTMLDivElement | null) => {
      outerRef.current = element;
      if (!element) {
        isStageCanvasCreated.current = false;
      }
      outerMeasureRef(element);
    },
    [outerMeasureRef]
  );

  const onStageRef = useCallback(
    (element: HTMLDivElement | null) => {
      stageEl.current = element;
      stageMeasureRef(element);
    },
    [stageMeasureRef]
  );

  useEffect(() => {
    if (outerWidth && outerHeight && !isStageCanvasCreated.current) {
      isStageCanvasCreated.current = true;
      player_create_canvas();
      const savedBackend = window.localStorage.getItem("dirplayer_renderer_backend");
      if (savedBackend) {
        try { set_renderer_backend(savedBackend); } catch { /* ignore */ }
      }
    }
  }, [outerWidth, outerHeight]);

  useEffect(() => {
    if (!outerWidth || !outerHeight) return;
    set_stage_size(outerWidth, outerHeight);
  }, [outerWidth, outerHeight]);

  // Before the user pans/zooms, keep the stage auto-centered on every resize.
  // After they interact, switch to delta-preserve mode so the viewport center
  // stays locked. This sidesteps all initialization-timing issues: the outer
  // container may resize several times as the WASM canvas causes layout reflows,
  // but each time we simply re-center, which is the correct initial behavior.
  useEffect(() => {
    if (!outerWidth || !outerHeight) return;
    if (!userHasPannedRef.current) {
      if (stageWidth && stageHeight) {
        const es = getEffectiveScale(scaleRef.current);
        setPan({
          x: (outerWidth - stageWidth * es) / 2,
          y: (outerHeight - stageHeight * es) / 2,
        });
      }
      return;
    }
    const prev = prevOuterSizeRef.current;
    if (prev && (prev.w !== outerWidth || prev.h !== outerHeight)) {
      setPan(cur => ({
        x: cur.x + (outerWidth - prev.w) / 2,
        y: cur.y + (outerHeight - prev.h) / 2,
      }));
    }
    prevOuterSizeRef.current = { w: outerWidth, h: outerHeight };
  }, [outerWidth, outerHeight, stageWidth, stageHeight]);

  // Trackpad pinch-to-zoom and two-finger pan via wheel events.
  // Must be a non-passive listener so we can call preventDefault().
  useEffect(() => {
    const el = outerRef.current;
    if (!el || !enableGestures) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const cx = e.clientX - rect.left;
      const cy = e.clientY - rect.top;
      markUserPanned();
      if (e.ctrlKey) {
        const factor = Math.pow(0.99, e.deltaY);
        const newScale = Math.max(MIN_SCALE, Math.min(MAX_SCALE, scaleRef.current * factor));
        const anchorX = (cx - panRef.current.x) / effectiveScaleRef.current;
        const anchorY = (cy - panRef.current.y) / effectiveScaleRef.current;
        const newEffectiveScale = getEffectiveScale(newScale);
        setScale(newScale);
        setPan({ x: cx - anchorX * newEffectiveScale, y: cy - anchorY * newEffectiveScale });
      } else {
        setPan(prev => ({ x: prev.x - e.deltaX, y: prev.y - e.deltaY }));
      }
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  // outerWidth/outerHeight used as a proxy for "container is mounted and measured"
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [outerWidth, outerHeight, enableGestures]);

  // Handle pointer-locked mouse movement (events fire on document, not the div)
  useEffect(() => {
    const handleLockedMouseMove = (e: MouseEvent) => {
      // `ownsPointerLock()`, not `document.pointerLockElement`: releasing here
      // on someone else's lock is what breaks mouse-look when a second
      // DirPlayer shares the page. See `lockedElRef`.
      if (ownsPointerLock()) {
        if (!wants_pointer_lock()) {
          document.exitPointerLock();
          lockedElRef.current = null;
          return;
        }
        mouse_move_delta(e.movementX, e.movementY);
      }
    };
    // Handle keyboard during pointer lock (focus may be on canvas, not the div)
    // Keys aimed inside the stage already reach its own handlers.
    const isStageKey = (e: KeyboardEvent) =>
      !!outerRef.current?.contains(e.target as Node);
    const handleKeyDown = (e: KeyboardEvent) => {
      if (ownsPointerLock()) {
        syncModifiersFrom(e);
        // Don't prevent ESC — browser needs it to exit pointer lock
        if (e.key !== "Escape") e.preventDefault();
        if (!e.repeat && !isStageKey(e)) {
          key_down(e.key, e.keyCode);
        }
      }
    };
    const handleKeyUp = (e: KeyboardEvent) => {
      if (ownsPointerLock() && !isStageKey(e)) {
        key_up(e.key, e.keyCode);
      }
    };
    // The page lost the focus: whatever is released from here on is not
    // reported to it, so start from no keys held.
    const handleBlur = () => release_all_keys();
    document.addEventListener("mousemove", handleLockedMouseMove);
    document.addEventListener("keydown", handleKeyDown);
    document.addEventListener("keyup", handleKeyUp);
    window.addEventListener("blur", handleBlur);
    return () => {
      window.removeEventListener("blur", handleBlur);
      document.removeEventListener("mousemove", handleLockedMouseMove);
      document.removeEventListener("keydown", handleKeyDown);
      document.removeEventListener("keyup", handleKeyUp);
    };
  }, []);

  useEffect(() => {
    player_set_picking_mode(pickingMode);
  }, [pickingMode]);

  // OS-clipboard bridge for editable Field/Text members. Listeners only act
  // when an editable member holds focus so they don't steal copy/paste from
  // unrelated host inputs (settings panels, etc.).
  useEffect(() => {
    // Returns true if the event originated from a native editable element that
    // isn't the hidden input proxy — those elements handle clipboard events
    // themselves and must not be intercepted even when a WASM field is focused.
    const isNativeEditable = (e: ClipboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (!target || target === hiddenInputRef.current) return false;
      const tag = target.tagName;
      return tag === 'INPUT' || tag === 'TEXTAREA' || target.isContentEditable;
    };

    const onCopy = (e: ClipboardEvent) => {
      if (!is_field_focused() || isNativeEditable(e)) return;
      const text = get_focused_field_selected_text();
      if (!text) return;
      e.preventDefault();
      e.clipboardData?.setData("text/plain", text);
      set_clipboard_mirror(text);
    };
    const onCut = (e: ClipboardEvent) => {
      if (!is_field_focused() || isNativeEditable(e)) return;
      const text = get_focused_field_selected_text();
      if (!text) return;
      e.preventDefault();
      e.clipboardData?.setData("text/plain", text);
      set_clipboard_mirror(text);
      delete_focused_field_selection();
    };
    const onPaste = (e: ClipboardEvent) => {
      if (!is_field_focused() || isNativeEditable(e)) return;
      const text = e.clipboardData?.getData("text/plain") ?? "";
      if (!text) return;
      e.preventDefault();
      paste_text_into_focused_field(text);
    };
    document.addEventListener("copy", onCopy);
    document.addEventListener("cut", onCut);
    document.addEventListener("paste", onPaste);
    return () => {
      document.removeEventListener("copy", onCopy);
      document.removeEventListener("cut", onCut);
      document.removeEventListener("paste", onPaste);
    };
  }, []);

  // Lay the proxy over the field (canvas rect from the VM) so the browser
  // scrolls the right part of the page into view above the keyboard.
  function positionTextProxy(rect: ArrayLike<number>) {
    const input = hiddenInputRef.current;
    if (!input || rect.length !== 4) return;
    const s = effectiveScaleRef.current;
    const p = panRef.current;
    input.style.left = `${p.x + rect[0] * s}px`;
    input.style.top = `${p.y + rect[1] * s}px`;
    input.style.width = `${Math.max(1, (rect[2] - rect[0]) * s)}px`;
    input.style.height = `${Math.max(1, (rect[3] - rect[1]) * s)}px`;
  }

  function resetTextProxyValue(input: HTMLInputElement) {
    input.value = TEXT_PROXY_SENTINEL;
    proxyShadowRef.current = TEXT_PROXY_SENTINEL;
    try {
      input.setSelectionRange(TEXT_PROXY_SENTINEL.length, TEXT_PROXY_SENTINEL.length);
    } catch {
      /* selection is best-effort */
    }
  }

  function openTextProxy(spriteId: number) {
    const input = hiddenInputRef.current;
    if (!input) return;
    // Already focused: the player may have dismissed the keyboard. Only a
    // fresh focus brings it back.
    if (document.activeElement === input) input.blur();
    touchProxyRef.current = true;
    isComposingRef.current = false;
    proxySpriteRef.current = spriteId;
    positionTextProxy(sprite_text_entry_rect(spriteId));
    input.focus();
    resetTextProxyValue(input);
    proxyOpenedAtRef.current = performance.now();
    if (proxyPollRef.current === null) {
      proxyPollRef.current = window.setInterval(pollTextProxy, 200);
    }
  }

  // Follow the field while it holds keyboard focus; close the keyboard once
  // the movie moves focus elsewhere (a new screen, focus given to a
  // non-editable sprite) or a host-declared entry disappears. The grace
  // period covers the mouseDown that sets the focus not having been
  // processed yet.
  function pollTextProxy() {
    const input = hiddenInputRef.current;
    if (!input || !touchProxyRef.current || document.activeElement !== input) {
      closeTextProxy();
      return;
    }
    const rect = focused_text_entry_rect(proxySpriteRef.current);
    if (rect.length === 4) {
      positionTextProxy(rect);
    } else if (performance.now() - proxyOpenedAtRef.current > 500) {
      input.blur();
    }
  }

  function closeTextProxy() {
    if (proxyPollRef.current !== null) {
      window.clearInterval(proxyPollRef.current);
      proxyPollRef.current = null;
    }
    if (!touchProxyRef.current) return;
    touchProxyRef.current = false;
    isComposingRef.current = false;
    proxySpriteRef.current = 0;
    const input = hiddenInputRef.current;
    if (!input) return;
    input.value = "";
    input.style.left = "0px";
    input.style.top = "0px";
    input.style.width = "1px";
    input.style.height = "1px";
  }

  function pressProxyKeys(keys: ProxyKey[]) {
    if (keys.length === 0) return;
    for (const k of keys) key_down(k.key, k.code);
    // Same deferred release as the character path in onInput: the keyDown
    // handler runs asynchronously and reads the key state.
    setTimeout(() => {
      for (const k of keys) key_up(k.key, k.code);
    }, 100);
  }

  // Deliver whatever the keyboard changed since the last call. `settle`
  // empties the proxy back to the sentinel afterwards; never done while a
  // composition is open, because rewriting the value under an IME breaks it.
  function syncTextProxy(settle: boolean) {
    const input = hiddenInputRef.current;
    if (!input) return;
    const value = input.value;
    const keys = diffProxyValue(proxyShadowRef.current, value);
    proxyShadowRef.current = value;
    pressProxyKeys(keys);
    if (settle && value !== TEXT_PROXY_SENTINEL) resetTextProxyValue(input);
  }

  useEffect(() => {
    const el = outerRef.current;
    if (!el) return;
    const onTouchEnd = (e: TouchEvent) => {
      const spriteId = pendingTouchEntryRef.current;
      if (!spriteId || e.touches.length > 0) return;
      pendingTouchEntryRef.current = 0;
      e.preventDefault();
      openTextProxy(spriteId);
    };
    el.addEventListener("touchend", onTouchEnd, { passive: false });
    return () => {
      el.removeEventListener("touchend", onTouchEnd);
    };
  // outerWidth/outerHeight used as a proxy for "container is mounted"
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [outerWidth, outerHeight]);

  useEffect(() => () => closeTextProxy(),
  // eslint-disable-next-line react-hooks/exhaustive-deps
  []);

  function pointerOuterPos(e: React.PointerEvent): Pt {
    const rect = outerRef.current?.getBoundingClientRect();
    return rect
      ? { x: e.clientX - rect.left, y: e.clientY - rect.top }
      : { x: 0, y: 0 };
  }

  function markUserPanned() {
    if (!userHasPannedRef.current) {
      userHasPannedRef.current = true;
      const el = outerRef.current;
      if (el) {
        const r = el.getBoundingClientRect();
        prevOuterSizeRef.current = { w: r.width, h: r.height };
      }
    }
  }

  function outerToCanvas(p: Pt): Pt {
    return {
      x: (p.x - panRef.current.x) / effectiveScaleRef.current,
      y: (p.y - panRef.current.y) / effectiveScaleRef.current,
    };
  }

  function isInsideCanvas(c: Pt): boolean {
    if (!stageWidth || !stageHeight) return false;
    return c.x >= 0 && c.y >= 0 && c.x < stageWidth && c.y < stageHeight;
  }

  function gestureCentroidAndDist(): { centroid: Pt; dist: number } {
    const pts = Array.from(activePointersRef.current.values());
    let cx = 0, cy = 0;
    for (const p of pts) { cx += p.x; cy += p.y; }
    cx /= pts.length; cy /= pts.length;
    let dist = 0;
    if (pts.length >= 2) {
      const dx = pts[0].x - pts[1].x;
      const dy = pts[0].y - pts[1].y;
      dist = Math.hypot(dx, dy);
    }
    return { centroid: { x: cx, y: cy }, dist };
  }

  // Do WE hold the pointer lock? Never release or act on one we did not take.
  function ownsPointerLock(): boolean {
    return !!lockedElRef.current && document.pointerLockElement === lockedElRef.current;
  }

  function dispatchVMMouse(name: "move" | "down" | "up", canvasX: number, canvasY: number, e: React.PointerEvent) {
    syncModifiersFrom(e);
    if (pickingMode) {
      if (name === "move") {
        mouse_move(canvasX, canvasY);
      }
      if (name === "down") {
        const channel = player_get_sprite_at(canvasX, canvasY);
        if (channel > 0) {
          player_set_debug_selected_channel(channel);
          dispatch(channelSelected(channel));
        }
      }
      return;
    }

    // PointerEvent.button: 0 = left/primary, 2 = right/secondary, 1 = middle.
    // For "move" the field reads as 0 even when no button is held, so we
    // only branch on it for down/up.
    const isRight = (name === "down" || name === "up") && e.button === 2;
    switch (name) {
      case "move":
        if (!ownsPointerLock()) {
          mouse_move(canvasX, canvasY);
        }
        if (textDragRef.current) {
          field_drag_extend_to(textDragRef.current.spriteId, canvasX, canvasY);
        }
        break;
      case "down": {
        if (isRight) {
          right_mouse_down(canvasX, canvasY);
          e.preventDefault();
          break;
        }
        const spriteId = player_get_sprite_at(canvasX, canvasY);
        const isEditable = spriteId > 0 && is_sprite_editable_field(spriteId);
        // A touch defers focusing the proxy to touchend (see
        // pendingTouchEntryRef); focusing here would not show the keyboard,
        // and a later focus() on an already focused input does nothing.
        const isTouch = e.pointerType === "touch" || e.pointerType === "pen";
        const touchEntrySprite = isTouch ? text_entry_sprite_at(canvasX, canvasY) : 0;
        const touchEntry = touchEntrySprite > 0;
        pendingTouchEntryRef.current = touchEntrySprite;
        mouse_down(canvasX, canvasY);
        if (isEditable) {
          e.preventDefault();
          if (!isTouch) hiddenInputRef.current?.focus();
          // Detect rapid repeat clicks on the same sprite for word/line select.
          const now = performance.now();
          const prev = lastClickRef.current;
          const sameSpot = !!prev
            && prev.spriteId === spriteId
            && (now - prev.t) < 500
            && Math.hypot(prev.x - canvasX, prev.y - canvasY) < 4;
          const count = sameSpot ? prev.count + 1 : 1;
          lastClickRef.current = { spriteId, t: now, x: canvasX, y: canvasY, count };
          if (count >= 3) {
            field_select_line_at(spriteId, canvasX, canvasY);
            textDragRef.current = null; // don't drag-extend after triple click
          } else if (count === 2) {
            field_select_word_at(spriteId, canvasX, canvasY);
            textDragRef.current = null;
          } else {
            field_set_caret_at(spriteId, canvasX, canvasY, e.shiftKey);
            textDragRef.current = { spriteId };
          }
        } else {
          textDragRef.current = null;
          lastClickRef.current = null;
          if (!touchEntry && document.activeElement === hiddenInputRef.current) {
            hiddenInputRef.current?.blur();
            outerRef.current?.focus();
          }
        }
        if (wants_pointer_lock() && !ownsPointerLock()) {
          const canvas = stageEl.current?.querySelector("canvas");
          if (canvas) {
            lockedElRef.current = canvas;
            canvas.requestPointerLock();
          }
        }
        break;
      }
      case "up":
        if (isRight) {
          right_mouse_up(canvasX, canvasY);
          break;
        }
        mouse_up(canvasX, canvasY);
        textDragRef.current = null;
        break;
    }
  }

  function onPointerDown(e: React.PointerEvent) {
    // Middle mouse button — pan the canvas without dispatching to the VM.
    if (enableGestures && e.button === 1 && e.pointerType === 'mouse') {
      e.preventDefault();
      const p = pointerOuterPos(e);
      middlePanRef.current = { startPointer: p, startPan: panRef.current };
      safeSetPointerCapture(e.currentTarget as HTMLElement, e.pointerId);
      setIsMiddlePanning(true);
      return;
    }

    const p = pointerOuterPos(e);
    activePointersRef.current.set(e.pointerId, p);
    safeSetPointerCapture(e.currentTarget as HTMLElement, e.pointerId);

    if (enableGestures && activePointersRef.current.size >= 2) {
      // Entering a multi-touch gesture. If a single-finger interaction was in
      // progress, send mouse_up so the VM doesn't see a stuck button.
      if (singleTouchActiveRef.current) {
        const c = outerToCanvas(p);
        mouse_up(c.x, c.y);
        singleTouchActiveRef.current = false;
      }
      singlePanRef.current = null;
      pendingTouchEntryRef.current = 0;
      const { centroid, dist } = gestureCentroidAndDist();
      gestureRef.current = {
        initialDist: dist || 1,
        initialScale: scaleRef.current,
        initialAnchor: {
          x: (centroid.x - panRef.current.x) / effectiveScaleRef.current,
          y: (centroid.y - panRef.current.y) / effectiveScaleRef.current,
        },
      };
      suppressCanvasUntilReleaseRef.current = true;
      return;
    }

    // Single-finger touch.
    if (suppressCanvasUntilReleaseRef.current) return;
    if (enableGestures && panModeRef.current) {
      // Hand-mode: drag pans the canvas instead of dispatching to the VM.
      singlePanRef.current = { startPointer: p, startPan: panRef.current };
      return;
    }
    const c = outerToCanvas(p);
    if (isInsideCanvas(c)) {
      singleTouchActiveRef.current = true;
      dispatchVMMouse("down", c.x, c.y, e);
    }
  }

  function onPointerMove(e: React.PointerEvent) {
    const p = pointerOuterPos(e);
    const isTracked = activePointersRef.current.has(e.pointerId);
    if (isTracked) {
      activePointersRef.current.set(e.pointerId, p);
    }

    if (middlePanRef.current) {
      markUserPanned();
      const sp = middlePanRef.current;
      setPan({
        x: sp.startPan.x + (p.x - sp.startPointer.x),
        y: sp.startPan.y + (p.y - sp.startPointer.y),
      });
      return;
    }

    if (enableGestures && isTracked && activePointersRef.current.size >= 2 && gestureRef.current) {
      markUserPanned();
      const { centroid, dist } = gestureCentroidAndDist();
      const g = gestureRef.current;
      let newScale = g.initialScale * (dist / g.initialDist);
      newScale = Math.max(MIN_SCALE, Math.min(MAX_SCALE, newScale));
      const newEffectiveScale = getEffectiveScale(newScale);
      setScale(newScale);
      setPan({
        x: centroid.x - g.initialAnchor.x * newEffectiveScale,
        y: centroid.y - g.initialAnchor.y * newEffectiveScale,
      });
      return;
    }

    if (suppressCanvasUntilReleaseRef.current) return;

    if (enableGestures && isTracked && singlePanRef.current) {
      markUserPanned();
      const sp = singlePanRef.current;
      setPan({
        x: sp.startPan.x + (p.x - sp.startPointer.x),
        y: sp.startPan.y + (p.y - sp.startPointer.y),
      });
      return;
    }

    // Skip hover dispatch while in hand mode — rollover/cursor changes would be
    // distracting when the user is navigating, not interacting.
    if (enableGestures && panModeRef.current && !isTracked) return;

    // Forward to the VM. This covers both hover (mouse with no button — pointer
    // not in the tracked map) and active drags (pointer down, in the map).
    const c = outerToCanvas(p);
    dispatchVMMouse("move", c.x, c.y, e);

    // Frontend-driven I-beam: stays "text" while a text drag is in flight,
    // OR the pointer is hovering an editable Field/Text sprite. Doing this
    // in JS instead of relying on the WASM draw_cursor avoids the case where
    // a per-frame draw_cursor sees a non-editable sprite under the pointer
    // (or no sprite at all when the drag wanders past the field edge) and
    // flips the cursor back to an arrow mid-selection.
    if (textDragRef.current) {
      if (!textCursor) setTextCursor(true);
    } else if (isInsideCanvas(c)) {
      const spriteId = player_get_sprite_at(c.x, c.y);
      const editable = spriteId > 0 && is_sprite_editable_field(spriteId);
      if (editable !== textCursor) setTextCursor(editable);
    } else if (textCursor) {
      setTextCursor(false);
    }
  }

  function onPointerUp(e: React.PointerEvent) {
    if (e.button === 1 && middlePanRef.current) {
      middlePanRef.current = null;
      setIsMiddlePanning(false);
      return;
    }

    if (!activePointersRef.current.has(e.pointerId)) return;
    const lastP = pointerOuterPos(e);
    const wasMultiTouch = activePointersRef.current.size >= 2;
    activePointersRef.current.delete(e.pointerId);

    if (wasMultiTouch) {
      if (activePointersRef.current.size < 2) {
        gestureRef.current = null;
      }
      // Stay suppressed until every finger is up — otherwise lifting one of two
      // fingers would turn the remaining touch into a spurious VM drag.
      if (activePointersRef.current.size === 0) {
        suppressCanvasUntilReleaseRef.current = false;
      }
      return;
    }

    if (singlePanRef.current) {
      singlePanRef.current = null;
    } else if (singleTouchActiveRef.current) {
      const c = outerToCanvas(lastP);
      dispatchVMMouse("up", c.x, c.y, e);
      singleTouchActiveRef.current = false;
      // Re-evaluate the cursor at the release position now that the drag is
      // over — without this the I-beam stays on after the user releases
      // outside an editable sprite.
      if (isInsideCanvas(c)) {
        const spriteId = player_get_sprite_at(c.x, c.y);
        const editable = spriteId > 0 && is_sprite_editable_field(spriteId);
        if (editable !== textCursor) setTextCursor(editable);
      } else if (textCursor) {
        setTextCursor(false);
      }
    }
    if (activePointersRef.current.size === 0) {
      suppressCanvasUntilReleaseRef.current = false;
    }
  }

  // Show minimap only when stage extends beyond the viewport — keeps it out
  // of the way for movies that fit comfortably on screen.
  // Snap the rendered scale to an integer physical-pixel multiple so canvas
  // pixels map to square physical pixels. At 125% Windows DPI (DPR=1.25),
  // scale=1.0 → 1.25 physical pixels per source pixel (non-integer, pixel-
  // walking). effectiveScale snaps to round(1.25)/1.25=0.8 → 1:1 physical.
  const dpr = typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1;
  const effectiveScale = getEffectiveScale(scale);
  const stageFitsInViewport =
    stageWidth && stageHeight && outerWidth && outerHeight &&
    pan.x >= 0 && pan.y >= 0 &&
    pan.x + stageWidth * effectiveScale <= outerWidth &&
    pan.y + stageHeight * effectiveScale <= outerHeight;
  const showMinimap = !stageFitsInViewport && !!stageWidth && !!stageHeight && !!outerWidth && !!outerHeight;

  // Snap the rendered translate to integer device pixels so sub-pixel pan
  // offsets don't cause the compositor to bilinear-filter the canvas.
  const tx = Math.round(pan.x * dpr) / dpr;
  const ty = Math.round(pan.y * dpr) / dpr;

  return (
    <div
      className={styles.container}
      ref={onContainerRef}
      tabIndex={0}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onContextMenu={e => e.preventDefault()}
      onKeyDown={e => {
        // When the hidden input is focused (editable field tapped), let its
        // own handlers + onInput drive key dispatch. Otherwise we'd double-fire
        // every key — both here on bubble and from the input's handler.
        if (document.activeElement === hiddenInputRef.current) return;
        e.preventDefault();
        syncModifiersFrom(e);
        // Pass browser key-repeats through: Director fires `on keyDown`
        // repeatedly while a key is held (OS auto-repeat), and event-driven
        // movies rely on that — e.g. Tetris soft-drops one row per repeated
        // keyDown while the down arrow is held. Movies that instead poll
        // `the keyPressed` in a loop are unaffected (they don't read keyDown).
        key_down(e.key, e.keyCode);
      }}
      onKeyUp={e => {
        if (document.activeElement === hiddenInputRef.current) return;
        key_up(e.key, e.keyCode);
        syncModifiersFrom(e);
      }}
    >
      <div
        className={styles.stageWrapper}
        style={{
          transform: `translate(${tx}px, ${ty}px) scale(${effectiveScale})`,
          cursor: pickingMode ? "crosshair" : isMiddlePanning ? "grabbing" : panMode ? "grab" : textCursor ? "text" : undefined,
        }}
      >
        <div
          ref={onStageRef}
          id="stage_canvas_container"
        />
      </div>
      <div
        className={styles.overlay}
        onPointerDown={e => e.stopPropagation()}
        onPointerMove={e => e.stopPropagation()}
        onPointerUp={e => e.stopPropagation()}
      >
        {enableGestures && (
          <button
            type="button"
            className={panMode ? styles.panToggleActive : styles.panToggle}
            onClick={() => setPanMode(v => !v)}
            title={panMode ? "Exit pan mode" : "Pan mode (one-finger drag pans)"}
            aria-pressed={panMode}
          >
            <PanIcon />
          </button>
        )}
        {enableGestures && showMinimap && stageWidth && stageHeight && outerWidth && outerHeight && (
          <MiniMap
            stageWidth={stageWidth}
            stageHeight={stageHeight}
            viewportWidth={outerWidth}
            viewportHeight={outerHeight}
            scale={effectiveScale}
            pan={pan}
            onPanChange={p => { markUserPanned(); setPan(p); }}
          />
        )}
      </div>
      {/* Hidden input for mobile virtual keyboard support.
          When an editable field sprite is tapped, this input receives focus
          to trigger the mobile keyboard. Key events are forwarded to WASM.
          pointer-events:none ensures it never intercepts stage touches. */}
      <input
        ref={hiddenInputRef}
        style={{
          position: 'absolute',
          left: 0,
          top: 0,
          width: '1px',
          height: '1px',
          opacity: 0.01,
          pointerEvents: 'none',
          zIndex: -1,
          // 16px keeps iOS from zooming the page when the proxy is focused.
          fontSize: '16px',
          color: 'transparent',
          caretColor: 'transparent',
          background: 'transparent',
          border: 0,
          padding: 0,
          outline: 'none',
        }}
        type="text"
        inputMode="text"
        enterKeyHint="done"
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="none"
        spellCheck={false}
        onBlur={() => closeTextProxy()}
        onKeyDown={e => {
          lastKeyCodeRef.current = e.keyCode;
          // A touch keyboard's placeholder keydown (keyCode 229) carries no
          // key; its text arrives through onInput.
          if (touchProxyRef.current && isPlaceholderKey(e)) return;
          // Handle special keys that don't produce input events.
          // Allow browser key-repeat through to wasm so holding e.g. Backspace
          // continuously deletes characters at the browser's repeat cadence
          // — exactly the behaviour users expect from an editable field. The
          // outer canvas handler still blocks repeats because Lingo's
          // keyPressed() polling drives held game keys, but the hidden input
          // is only focused when an editable text/field sprite is active so
          // letting repeats through here is safe.
          if ((e.metaKey || e.ctrlKey) && (e.key === 'a' || e.key === 'A')) {
            e.preventDefault();
            field_select_all();
            return;
          }
          // Forward modifier key presses to keep the keyboard manager in sync.
          // Required so is_shift_down() / is_control_down() return correct
          // values when the hidden input is focused (editable field active).
          // 'AltGraph' is the right-Alt key on German / Nordic layouts -- the
          // browser fires it BEFORE the resolved character (€, @, |, [, ])
          // arrives via onInput, and wasm's is_alt_graph_down() needs to be
          // truthy by then so the insertion gate doesn't treat the char as
          // a Ctrl shortcut.
          if (e.key === 'Shift' || e.key === 'Control' || e.key === 'Meta'
              || e.key === 'Alt' || e.key === 'AltGraph') {
            sentKeysRef.current.add(e.key);
            key_down(e.key, e.keyCode);
            return;
          }
          const special = ['Enter', 'Backspace', 'Tab', 'ArrowUp', 'ArrowDown',
                           'ArrowLeft', 'ArrowRight', 'Escape', 'Delete',
                           'Home', 'End'];
          if (special.includes(e.key)) {
            e.preventDefault();
            sentKeysRef.current.add(e.key);
            key_down(e.key, e.keyCode);
          }
          // Regular characters flow through to onInput below
        }}
        onKeyUp={e => {
          if (touchProxyRef.current && isPlaceholderKey(e)) return;
          // Typed characters get their key_up from onInput.
          if (!sentKeysRef.current.delete(e.key)) return;
          key_up(e.key, e.keyCode);
        }}
        onCompositionStart={() => {
          isComposingRef.current = true;
          // Touch keyboards compose ordinary words too; their text is
          // delivered as key presses by the diff in onInput instead.
          if (touchProxyRef.current) return;
          ime_composition_start();
        }}
        onCompositionUpdate={e => {
          if (touchProxyRef.current) return;
          ime_composition_update(e.data ?? "");
        }}
        onCompositionEnd={e => {
          if (touchProxyRef.current) {
            isComposingRef.current = false;
            syncTextProxy(true);
            return;
          }
          ime_composition_end(e.data ?? "");
          isComposingRef.current = false;
          // Clear so the trailing onInput (which fires with the committed text)
          // doesn't re-dispatch as plain key_downs.
          (e.currentTarget as HTMLInputElement).value = '';
        }}
        onInput={e => {
          if (touchProxyRef.current) {
            const composing = isComposingRef.current
              || !!(e.nativeEvent as InputEvent).isComposing;
            syncTextProxy(!composing);
            return;
          }
          // Skip while IME composition owns the input — compositionend commits
          // the final string via ime_composition_end above.
          if (isComposingRef.current) return;
          // Catch characters from virtual keyboards (and desktop as fallback).
          // Virtual keyboards may not fire individual keyDown events for characters.
          const input = e.currentTarget;
          const value = input.value;
          if (value) {
            // Use toUpperCase().charCodeAt(0) to match JS keyCode convention
            // (e.g. 'a' → 65 not 97) so the keyboard_map maps correctly.
            const chars = value.split('');
            // One character from a real keydown: use its keyCode (` is 192).
            const real = lastKeyCodeRef.current;
            lastKeyCodeRef.current = 0;
            const codeOf = (ch: string) =>
              chars.length === 1 && real && real !== 229 ? real : ch.toUpperCase().charCodeAt(0);
            for (let i = 0; i < chars.length; i++) {
              key_down(chars[i], codeOf(chars[i]));
            }
            input.value = '';
            // Defer key_up so the async keyDown command handler can read
            // keyboard state (the key, the keyCode) before it's cleared.
            // key_down() sets state immediately but the handler runs async.
            setTimeout(() => {
              for (let i = 0; i < chars.length; i++) {
                key_up(chars[i], codeOf(chars[i]));
              }
            }, 100);
          }
        }}
      />
      {showControls && (
        <div 
          className={styles.controlBar} 
          onPointerDown={e => e.stopPropagation()}
          onPointerMove={e => e.stopPropagation()}
          onPointerUp={e => e.stopPropagation()}>
          <button
            className={pickingMode ? styles.pickButtonActive : styles.pickButton}
            onClick={() => setPickingMode(!pickingMode)}
            title="Pick sprite"
          >
            Pick
          </button>
          <ZoomSlider scale={scale} setScale={setScale} />
        </div>
      )}
    </div>
  );
}
