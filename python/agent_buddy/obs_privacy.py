"""Zero-plugin OBS Studio Whitelist Privacy Blur director (OBS WebSocket v5).

Designed to be shared cleanly between ``agent-buddy`` and ``dcc-mcp-obs`` with
zero third-party dependencies.

Architecture (OBS 32 built-in filters only — zero plugins required):
  - Dedicated scene (default ``"DCC Buddy Privacy Stage"``):
    - **Layer 0 (Backdrop Blur)**: ``monitor_capture`` covering the full work
      area (e.g. ``2360x1544`` scaled to ``1920x1080``) with two built-in OBS
      filters:
        1. ``PrivacyBlurScale`` (``scale_filter``: ``96x54``, bilinear)
        2. ``StudioBackdropDim`` (``color_filter_v2``: dimmed & desaturated)
    - **Layers 1..5 (Dynamic Crisp Whitelist Spotlights)**: up to 5 reusable
      ``monitor_capture`` spotlight slots (``Spotlight_0..4``) with ZERO blur
      filters, cropped and positioned dynamically via ``SetSceneItemTransform``
      so ONLY whitelisted application windows render sharp while every other
      pixel on the desktop (background IDE, terminals, taskbar, window gaps)
      remains smoothly frosted-blurred.

Coordinate alignment guarantee:
  Every monitor physical pixel ``(x, y)`` inside ``work_area=(wx, wy, ww, wh)``
  maps linearly to ``((x - wx) * canvas_w / ww, (y - wy) * canvas_h / wh)``.
  Spotlight crops use the exact same linear scale and integer pixel boundaries,
  ensuring 100% pixel-for-pixel registration with zero drift or background
  leakage.
"""

from __future__ import annotations

import contextlib
import time
from typing import Any, Dict, Iterator, List, Mapping, Optional, Sequence, Tuple, Union

DEFAULT_SCENE_NAME = "DCC Buddy Privacy Stage"
DEFAULT_BACKDROP_SOURCE_NAME = "DCC Buddy Privacy Backdrop"
DEFAULT_CRISP_SOURCE_NAME = "DCC Buddy Privacy Crisp"
DEFAULT_SPOTLIGHT_PREFIX = "Spotlight_"
DEFAULT_MAX_SPOTLIGHTS = 5

PRIVACY_BLUR_FILTER_NAME = "PrivacyBlurScale"
PRIVACY_BLUR_FILTER_KIND = "scale_filter"
DEFAULT_BLUR_RESOLUTION = "96x54"
DEFAULT_BLUR_SAMPLING = "bilinear"

STUDIO_DIM_FILTER_NAME = "StudioBackdropDim"
STUDIO_DIM_FILTER_KIND = "color_filter_v2"
DEFAULT_DIM_FILTER_SETTINGS: Dict[str, Any] = {
    "brightness": -0.22,
    "contrast": -0.08,
    "saturation": -0.40,
}

# OBS_ALIGN_TOP (4) | OBS_ALIGN_LEFT (1) == 5
OBS_ALIGN_TOP_LEFT = 5

RectInput = Union[
    Tuple[float, float, float, float],
    Sequence[float],
    Mapping[str, Any],
]


def parse_resolution(resolution: str) -> Tuple[int, int]:
    """Parse an OBS ``scale_filter`` resolution string like ``'96x54'``."""
    if not isinstance(resolution, str) or "x" not in resolution.lower():
        raise ValueError(f"Invalid OBS resolution string: {resolution!r} (expected 'WxH')")
    parts = resolution.lower().split("x", 1)
    try:
        w, h = int(parts[0].strip()), int(parts[1].strip())
    except ValueError as exc:
        raise ValueError(f"Invalid OBS resolution string: {resolution!r}") from exc
    if w <= 0 or h <= 0:
        raise ValueError(f"OBS resolution dimensions must be positive, got {w}x{h}")
    return w, h


def coerce_rect(rect: RectInput) -> Tuple[float, float, float, float]:
    """Normalize a ``(x, y, w, h)`` tuple/list or ``{x, y, width, height}`` mapping."""
    if isinstance(rect, Mapping):
        try:
            x = float(rect["x"])
            y = float(rect["y"])
            w = float(rect["width"] if "width" in rect else rect["w"])
            h = float(rect["height"] if "height" in rect else rect["h"])
        except (KeyError, TypeError, ValueError) as exc:
            raise ValueError(f"Invalid rect mapping: {rect!r}") from exc
        return x, y, w, h
    if isinstance(rect, (tuple, list)) and len(rect) == 4:
        try:
            return float(rect[0]), float(rect[1]), float(rect[2]), float(rect[3])
        except (TypeError, ValueError) as exc:
            raise ValueError(f"Invalid rect sequence: {rect!r}") from exc
    raise ValueError(f"Unsupported rect format: {rect!r} (expected 4-tuple or dict)")


class ObsPrivacyDirector:
    """Manage a zero-plugin OBS Whitelist Privacy Blur scene over OBS WebSocket v5.

    Parameters
    ----------
    obs_client:
        Any OBS WebSocket v5 client exposing ``call(request_type, request_data=None) -> dict``.
    scene_name:
        Dedicated OBS scene name to create/reuse (default ``"DCC Buddy Privacy Stage"``).
    monitor_size:
        Physical monitor resolution ``(mon_w, mon_h)`` captured by ``monitor_capture``.
    work_area:
        Visible desktop work area ``(wx, wy, ww, wh)`` in physical monitor coordinates
        (excludes taskbar/dock so the taskbar is never leaked).
    canvas_size:
        OBS base/output canvas size ``(canvas_w, canvas_h)``.
    max_spotlights:
        Number of reusable crisp spotlight slots (default ``5`` for ``Spotlight_0..4``).
    inset_px:
        Optional inward pixel trim applied to every spotlight rect (default ``0``) to
        suppress any residual window border or shadow artifacts.
    capture_cursor:
        Whether ``monitor_capture`` should capture the OS hardware cursor (default ``False``).
    capture_method:
        Windows ``monitor_capture`` capture method (``2`` = Windows Graphics Capture).
    blur_resolution:
        Downscale target for ``PrivacyBlurScale`` (``scale_filter``), default ``"96x54"``.
    blur_sampling:
        Sampling mode for ``PrivacyBlurScale``, default ``"bilinear"``.
    backdrop_dim_settings:
        Settings dict for ``StudioBackdropDim`` (``color_filter_v2``).
    backdrop_source_name:
        Optional custom input name for the blurred backdrop ``monitor_capture``.
    crisp_source_name:
        Optional custom input name for the shared crisp ``monitor_capture`` source.
    share_crisp_source:
        When ``True`` (default), all spotlight slots are independent OBS SceneItems
        referencing a single crisp ``monitor_capture`` input (frame-locked, minimal GPU
        overhead). When ``False``, each slot uses a distinct ``Spotlight_<i>`` input.
    """

    def __init__(
        self,
        obs_client: Any,
        scene_name: str = DEFAULT_SCENE_NAME,
        monitor_size: Tuple[int, int] = (2360, 1640),
        work_area: Tuple[int, int, int, int] = (0, 0, 2360, 1544),
        canvas_size: Tuple[int, int] = (1920, 1080),
        *,
        max_spotlights: int = DEFAULT_MAX_SPOTLIGHTS,
        inset_px: int = 0,
        capture_cursor: bool = False,
        capture_method: int = 2,
        blur_resolution: str = DEFAULT_BLUR_RESOLUTION,
        blur_sampling: str = DEFAULT_BLUR_SAMPLING,
        backdrop_dim_settings: Optional[Mapping[str, Any]] = None,
        backdrop_source_name: Optional[str] = None,
        crisp_source_name: Optional[str] = None,
        share_crisp_source: bool = True,
    ) -> None:
        mon_w, mon_h = int(monitor_size[0]), int(monitor_size[1])
        wx, wy, ww, wh = (
            int(work_area[0]),
            int(work_area[1]),
            int(work_area[2]),
            int(work_area[3]),
        )
        can_w, can_h = int(canvas_size[0]), int(canvas_size[1])

        if mon_w <= 0 or mon_h <= 0:
            raise ValueError(f"monitor_size must be positive, got {monitor_size!r}")
        if ww <= 0 or wh <= 0:
            raise ValueError(f"work_area width/height must be positive, got {work_area!r}")
        if can_w <= 0 or can_h <= 0:
            raise ValueError(f"canvas_size must be positive, got {canvas_size!r}")
        if max_spotlights < 1:
            raise ValueError(f"max_spotlights must be >= 1, got {max_spotlights!r}")
        if inset_px < 0:
            raise ValueError(f"inset_px must be >= 0, got {inset_px!r}")

        self._blur_w, self._blur_h = parse_resolution(blur_resolution)

        self._obs = obs_client
        self.scene_name = str(scene_name)
        self.monitor_size: Tuple[int, int] = (mon_w, mon_h)
        self.work_area: Tuple[int, int, int, int] = (wx, wy, ww, wh)
        self.canvas_size: Tuple[int, int] = (can_w, can_h)
        self.max_spotlights = int(max_spotlights)
        self.inset_px = int(inset_px)
        self.capture_cursor = bool(capture_cursor)
        self.capture_method = int(capture_method)
        self.blur_resolution = f"{self._blur_w}x{self._blur_h}"
        self.blur_sampling = str(blur_sampling)
        self.backdrop_dim_settings: Dict[str, Any] = dict(
            DEFAULT_DIM_FILTER_SETTINGS if backdrop_dim_settings is None else backdrop_dim_settings
        )
        self.backdrop_source_name = backdrop_source_name or DEFAULT_BACKDROP_SOURCE_NAME
        self.crisp_source_name = crisp_source_name or DEFAULT_CRISP_SOURCE_NAME
        self.share_crisp_source = bool(share_crisp_source)
        self.spotlight_slot_names: List[str] = [
            f"{DEFAULT_SPOTLIGHT_PREFIX}{i}" for i in range(self.max_spotlights)
        ]

        self._previous_scene_name: Optional[str] = None
        self._backdrop_item_id: Optional[int] = None
        self._spotlight_item_ids: List[int] = []
        self._monitor_id: Optional[str] = None
        self._is_setup = False

    @property
    def previous_scene_name(self) -> Optional[str]:
        """OBS program scene active immediately prior to :meth:`setup`."""
        return self._previous_scene_name

    @property
    def backdrop_item_id(self) -> Optional[int]:
        """OBS sceneItemId of Layer 0 (Backdrop Blur)."""
        return self._backdrop_item_id

    @property
    def spotlight_item_ids(self) -> List[int]:
        """OBS sceneItemIds of Layers 1..N (Crisp Whitelist Spotlights)."""
        return list(self._spotlight_item_ids)

    @property
    def is_setup(self) -> bool:
        """Return ``True`` once :meth:`setup` has initialized the scene."""
        return self._is_setup

    # ------------------------------------------------------------------
    # Pure geometry & transform math (side-effect free, unit-testable)
    # ------------------------------------------------------------------

    def compute_backdrop_transform(self) -> Dict[str, Any]:
        """Compute the OBS ``SceneItemTransform`` for Layer 0 (Backdrop Blur).

        Because ``PrivacyBlurScale`` (``scale_filter``) downscales the backdrop
        source to ``blur_w x blur_h`` (e.g. ``96x54``) *before* scene-item
        cropping, the work-area crop margins (e.g. taskbar height) are scaled
        proportionally into post-filter coordinates so the taskbar is cropped
        out cleanly and ``OBS_BOUNDS_STRETCH`` fills the entire canvas.
        """
        mon_w, mon_h = self.monitor_size
        wx, wy, ww, wh = self.work_area
        can_w, can_h = self.canvas_size
        bw, bh = self._blur_w, self._blur_h

        vis_l = max(0, wx)
        vis_t = max(0, wy)
        vis_r = min(mon_w, wx + ww)
        vis_b = min(mon_h, wy + wh)

        crop_l = int(round((vis_l / mon_w) * bw))
        crop_t = int(round((vis_t / mon_h) * bh))
        crop_r = int(round((max(0, mon_w - vis_r) / mon_w) * bw))
        crop_b = int(round((max(0, mon_h - vis_b) / mon_h) * bh))

        # Never allow horizontal/vertical crops to collapse the filtered frame to <= 0 px
        if crop_l + crop_r >= bw:
            crop_l = min(crop_l, max(0, bw - 1))
            crop_r = max(0, bw - 1 - crop_l)
        if crop_t + crop_b >= bh:
            crop_t = min(crop_t, max(0, bh - 1))
            crop_b = max(0, bh - 1 - crop_t)

        return {
            "alignment": OBS_ALIGN_TOP_LEFT,
            "boundsType": "OBS_BOUNDS_STRETCH",
            "boundsAlignment": OBS_ALIGN_TOP_LEFT,
            "boundsWidth": float(can_w),
            "boundsHeight": float(can_h),
            "positionX": 0.0,
            "positionY": 0.0,
            "rotation": 0.0,
            "cropLeft": crop_l,
            "cropTop": crop_t,
            "cropRight": crop_r,
            "cropBottom": crop_b,
        }

    def compute_spotlight_transform(
        self,
        rect: RectInput,
        *,
        inset_px: Optional[int] = None,
    ) -> Optional[Dict[str, Any]]:
        """Map a physical monitor window rect to an exact OBS spotlight transform.

        Returns ``None`` if the rect is degenerate, entirely outside the visible
        work area, or collapsed to zero width/height after applying ``inset_px``.
        """
        eff_inset = self.inset_px if inset_px is None else int(inset_px)
        if eff_inset < 0:
            raise ValueError(f"inset_px must be >= 0, got {eff_inset!r}")

        rx, ry, rw, rh = coerce_rect(rect)
        if rw <= 0.0 or rh <= 0.0:
            return None

        mon_w, mon_h = self.monitor_size
        wx, wy, ww, wh = self.work_area
        can_w, can_h = self.canvas_size

        vis_l = max(0, wx)
        vis_t = max(0, wy)
        vis_r = min(mon_w, wx + ww)
        vis_b = min(mon_h, wy + wh)

        x0 = max(vis_l, int(round(rx)) + eff_inset)
        y0 = max(vis_t, int(round(ry)) + eff_inset)
        x1 = min(vis_r, int(round(rx + rw)) - eff_inset)
        y1 = min(vis_b, int(round(ry + rh)) - eff_inset)

        if x1 <= x0 or y1 <= y0:
            return None

        scale_x = float(can_w) / float(ww)
        scale_y = float(can_h) / float(wh)

        pos_x = (x0 - wx) * scale_x
        pos_y = (y0 - wy) * scale_y

        crop_l = x0
        crop_t = y0
        crop_r = mon_w - x1
        crop_b = mon_h - y1

        return {
            "alignment": OBS_ALIGN_TOP_LEFT,
            "boundsType": "OBS_BOUNDS_NONE",
            "positionX": pos_x,
            "positionY": pos_y,
            "scaleX": scale_x,
            "scaleY": scale_y,
            "rotation": 0.0,
            "cropLeft": crop_l,
            "cropTop": crop_t,
            "cropRight": crop_r,
            "cropBottom": crop_b,
        }

    # ------------------------------------------------------------------
    # OBS WebSocket v5 orchestration
    # ------------------------------------------------------------------

    def _resolve_monitor_id(self, input_name: str) -> Optional[str]:
        try:
            resp = self._obs.call(
                "GetInputPropertiesListPropertyItems",
                {"inputName": input_name, "propertyName": "monitor_id"},
            )
            items = resp.get("propertyItems") or []
            real = [
                m
                for m in items
                if m.get("itemEnabled", True) and m.get("itemValue") not in (None, "", "DUMMY")
            ]
            if real:
                return str(real[0]["itemValue"])
        except Exception:
            pass
        return None

    def _configure_monitor_input(self, input_name: str) -> None:
        if self._monitor_id is None:
            self._monitor_id = self._resolve_monitor_id(input_name)
        settings: Dict[str, Any] = {
            "method": self.capture_method,
            "capture_cursor": self.capture_cursor,
        }
        if self._monitor_id is not None:
            settings["monitor_id"] = self._monitor_id
        self._obs.call(
            "SetInputSettings",
            {
                "inputName": input_name,
                "inputSettings": settings,
                "overlay": True,
            },
        )

    def _ensure_filter(
        self,
        source_name: str,
        filter_name: str,
        filter_kind: str,
        filter_settings: Dict[str, Any],
        existing_filters: set[str],
    ) -> None:
        if filter_name in existing_filters:
            self._obs.call(
                "SetSourceFilterSettings",
                {
                    "sourceName": source_name,
                    "filterName": filter_name,
                    "filterSettings": filter_settings,
                    "overlay": False,
                },
            )
            self._obs.call(
                "SetSourceFilterEnabled",
                {
                    "sourceName": source_name,
                    "filterName": filter_name,
                    "filterEnabled": True,
                },
            )
        else:
            self._obs.call(
                "CreateSourceFilter",
                {
                    "sourceName": source_name,
                    "filterName": filter_name,
                    "filterKind": filter_kind,
                    "filterSettings": filter_settings,
                },
            )
            existing_filters.add(filter_name)

    def _ensure_input_in_scene(
        self,
        input_name: str,
        existing_inputs: set[str],
        scene_items: List[Dict[str, Any]],
        *,
        enabled: bool,
    ) -> int:
        matched = next((it for it in scene_items if it.get("sourceName") == input_name), None)
        if matched is not None:
            return int(matched["sceneItemId"])
        if input_name in existing_inputs:
            created = self._obs.call(
                "CreateSceneItem",
                {
                    "sceneName": self.scene_name,
                    "sourceName": input_name,
                    "sceneItemEnabled": enabled,
                },
            )
            return int(created["sceneItemId"])
        created = self._obs.call(
            "CreateInput",
            {
                "sceneName": self.scene_name,
                "inputName": input_name,
                "inputKind": "monitor_capture",
                "inputSettings": {
                    "method": self.capture_method,
                    "capture_cursor": self.capture_cursor,
                },
                "sceneItemEnabled": enabled,
            },
        )
        existing_inputs.add(input_name)
        return int(created["sceneItemId"])

    def setup(self, *, switch_scene: bool = True) -> Dict[str, Any]:
        """Create or reuse the Privacy Stage scene, blurred backdrop, and spotlight slots.

        Switches the active OBS program scene to ``self.scene_name`` when
        ``switch_scene=True`` (default) and records the previous program scene
        for :meth:`restore_scene`.
        """
        scene_list = self._obs.call("GetSceneList") or {}
        self._previous_scene_name = scene_list.get("currentProgramSceneName")
        existing_scenes = {s.get("sceneName") for s in (scene_list.get("scenes") or [])}
        if self.scene_name not in existing_scenes:
            self._obs.call("CreateScene", {"sceneName": self.scene_name})

        inputs_resp = self._obs.call("GetInputList") or {}
        existing_inputs = {
            str(inp["inputName"])
            for inp in (inputs_resp.get("inputs") or [])
            if inp.get("inputName")
        }
        items_resp = self._obs.call("GetSceneItemList", {"sceneName": self.scene_name}) or {}
        scene_items: List[Dict[str, Any]] = list(items_resp.get("sceneItems") or [])

        # ── Layer 0: Blurred & Dimmed Backdrop ──
        backdrop_id = self._ensure_input_in_scene(
            self.backdrop_source_name,
            existing_inputs,
            scene_items,
            enabled=True,
        )
        self._configure_monitor_input(self.backdrop_source_name)

        filters_resp = self._obs.call(
            "GetSourceFilterList",
            {"sourceName": self.backdrop_source_name},
        ) or {}
        existing_filters = {
            str(f["filterName"])
            for f in (filters_resp.get("filters") or [])
            if f.get("filterName")
        }
        self._ensure_filter(
            self.backdrop_source_name,
            PRIVACY_BLUR_FILTER_NAME,
            PRIVACY_BLUR_FILTER_KIND,
            {
                "resolution": self.blur_resolution,
                "sampling": self.blur_sampling,
                "undistort": False,
            },
            existing_filters,
        )
        self._ensure_filter(
            self.backdrop_source_name,
            STUDIO_DIM_FILTER_NAME,
            STUDIO_DIM_FILTER_KIND,
            dict(self.backdrop_dim_settings),
            existing_filters,
        )

        self._obs.call(
            "SetSceneItemTransform",
            {
                "sceneName": self.scene_name,
                "sceneItemId": backdrop_id,
                "sceneItemTransform": self.compute_backdrop_transform(),
            },
        )
        self._obs.call(
            "SetSceneItemEnabled",
            {
                "sceneName": self.scene_name,
                "sceneItemId": backdrop_id,
                "sceneItemEnabled": True,
            },
        )

        # ── Layers 1..N: Dynamic Crisp Whitelist Spotlight Slots (ZERO filters) ──
        spotlight_ids: List[int] = []
        if self.share_crisp_source:
            existing_crisp_items = [
                int(it["sceneItemId"])
                for it in scene_items
                if it.get("sourceName") == self.crisp_source_name
            ]
            if existing_crisp_items:
                spotlight_ids.extend(existing_crisp_items[: self.max_spotlights])
            elif self.crisp_source_name in existing_inputs:
                created = self._obs.call(
                    "CreateSceneItem",
                    {
                        "sceneName": self.scene_name,
                        "sourceName": self.crisp_source_name,
                        "sceneItemEnabled": False,
                    },
                )
                spotlight_ids.append(int(created["sceneItemId"]))
            else:
                created = self._obs.call(
                    "CreateInput",
                    {
                        "sceneName": self.scene_name,
                        "inputName": self.crisp_source_name,
                        "inputKind": "monitor_capture",
                        "inputSettings": {
                            "method": self.capture_method,
                            "capture_cursor": self.capture_cursor,
                        },
                        "sceneItemEnabled": False,
                    },
                )
                existing_inputs.add(self.crisp_source_name)
                spotlight_ids.append(int(created["sceneItemId"]))

            while len(spotlight_ids) < self.max_spotlights:
                created = self._obs.call(
                    "CreateSceneItem",
                    {
                        "sceneName": self.scene_name,
                        "sourceName": self.crisp_source_name,
                        "sceneItemEnabled": False,
                    },
                )
                spotlight_ids.append(int(created["sceneItemId"]))

            self._configure_monitor_input(self.crisp_source_name)
        else:
            for slot_name in self.spotlight_slot_names:
                item_id = self._ensure_input_in_scene(
                    slot_name,
                    existing_inputs,
                    scene_items,
                    enabled=False,
                )
                self._configure_monitor_input(slot_name)
                spotlight_ids.append(item_id)

        # Disable any unmanaged extra scene items in this dedicated scene so nothing leaks
        managed_ids = {backdrop_id, *spotlight_ids}
        for it in scene_items:
            iid = int(it["sceneItemId"])
            if iid not in managed_ids:
                self._obs.call(
                    "SetSceneItemEnabled",
                    {
                        "sceneName": self.scene_name,
                        "sceneItemId": iid,
                        "sceneItemEnabled": False,
                    },
                )

        # Enforce exact z-order: Backdrop at index 0 (bottom), Spotlights at 1..N (top)
        self._obs.call(
            "SetSceneItemIndex",
            {
                "sceneName": self.scene_name,
                "sceneItemId": backdrop_id,
                "sceneItemIndex": 0,
            },
        )
        for slot_idx, item_id in enumerate(spotlight_ids):
            self._obs.call(
                "SetSceneItemIndex",
                {
                    "sceneName": self.scene_name,
                    "sceneItemId": item_id,
                    "sceneItemIndex": slot_idx + 1,
                },
            )
            self._obs.call(
                "SetSceneItemEnabled",
                {
                    "sceneName": self.scene_name,
                    "sceneItemId": item_id,
                    "sceneItemEnabled": False,
                },
            )

        self._backdrop_item_id = backdrop_id
        self._spotlight_item_ids = spotlight_ids
        self._is_setup = True

        if switch_scene:
            self._obs.call("SetCurrentProgramScene", {"sceneName": self.scene_name})

        return {
            "scene_name": self.scene_name,
            "previous_scene_name": self._previous_scene_name,
            "backdrop_item_id": backdrop_id,
            "spotlight_item_ids": list(spotlight_ids),
            "monitor_id": self._monitor_id,
        }

    def set_whitelist_rects(
        self,
        rects: Sequence[RectInput],
        *,
        inset_px: Optional[int] = None,
    ) -> List[Dict[str, Any]]:
        """Expose ONLY ``rects`` as crisp spotlights and disable all unused slots.

        Every pixel outside the given rects remains covered by the blurred and
        dimmed Layer 0 backdrop.
        """
        if not self._is_setup:
            raise RuntimeError("ObsPrivacyDirector.setup() must be called before set_whitelist_rects()")

        transforms: List[Dict[str, Any]] = []
        for rect in rects:
            if len(transforms) >= len(self._spotlight_item_ids):
                break
            tf = self.compute_spotlight_transform(rect, inset_px=inset_px)
            if tf is not None:
                transforms.append(tf)

        for slot_idx, item_id in enumerate(self._spotlight_item_ids):
            if slot_idx < len(transforms):
                self._obs.call(
                    "SetSceneItemTransform",
                    {
                        "sceneName": self.scene_name,
                        "sceneItemId": item_id,
                        "sceneItemTransform": transforms[slot_idx],
                    },
                )
                self._obs.call(
                    "SetSceneItemEnabled",
                    {
                        "sceneName": self.scene_name,
                        "sceneItemId": item_id,
                        "sceneItemEnabled": True,
                    },
                )
            else:
                self._obs.call(
                    "SetSceneItemEnabled",
                    {
                        "sceneName": self.scene_name,
                        "sceneItemId": item_id,
                        "sceneItemEnabled": False,
                    },
                )

        return transforms

    def clear_spotlights(self) -> List[Dict[str, Any]]:
        """Disable every spotlight slot so 100% of the desktop is frosted-blurred."""
        return self.set_whitelist_rects([])

    def restore_scene(self, prev_scene_name: Optional[str] = None) -> Optional[str]:
        """Switch OBS back to ``prev_scene_name`` (or the scene active before :meth:`setup`)."""
        target = self._previous_scene_name if prev_scene_name is None else prev_scene_name
        if not target:
            return None
        self._obs.call("SetCurrentProgramScene", {"sceneName": target})
        return target

    def __enter__(self) -> "ObsPrivacyDirector":
        self.setup()
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.restore_scene()


class ObsTransitionPrivacyVeil:
    """Zero-deadlock, sub-millisecond single-capture OBS privacy blur veil.

    On Windows 11 OBS 32+, activating multiple concurrent WGC ``monitor_capture``
    inputs against the same display can deadlock ``SetCurrentProgramScene``.
    ``ObsTransitionPrivacyVeil`` avoids creating any second WGC capture input by
    attaching OBS's built-in ``scale_filter`` (``96x54`` bilinear Gaussian-style
    downscale) and ``color_filter_v2`` (dark dim) directly onto the existing
    active capture source (e.g. ``"Apps Only Capture"``) and toggling them in
    ``< 1 ms`` around every window switch, close, or re-tile so background
    sensitive windows can never flash into a recording.
    """

    def __init__(
        self,
        obs_client: Any,
        *,
        source_name: str = "Apps Only Capture",
        blur_resolution: str = DEFAULT_BLUR_RESOLUTION,
        blur_sampling: str = DEFAULT_BLUR_SAMPLING,
        backdrop_dim_settings: Optional[Mapping[str, Any]] = None,
    ) -> None:
        self._obs = obs_client
        self.source_name = str(source_name)
        bw, bh = parse_resolution(blur_resolution)
        self.blur_resolution = f"{bw}x{bh}"
        self.blur_sampling = str(blur_sampling)
        self.backdrop_dim_settings: Dict[str, Any] = dict(
            DEFAULT_DIM_FILTER_SETTINGS if backdrop_dim_settings is None else backdrop_dim_settings
        )
        self._blurred = False

    @property
    def is_blurred(self) -> bool:
        return self._blurred

    def setup(self, *, start_blurred: bool = False) -> Dict[str, Any]:
        """Ensure built-in privacy blur + dim filters exist on ``self.source_name``."""
        flts_resp = self._obs.call("GetSourceFilterList", {"sourceName": self.source_name}) or {}
        existing = {str(f["filterName"]) for f in (flts_resp.get("filters") or []) if f.get("filterName")}
        if PRIVACY_BLUR_FILTER_NAME not in existing:
            self._obs.call(
                "CreateSourceFilter",
                {
                    "sourceName": self.source_name,
                    "filterName": PRIVACY_BLUR_FILTER_NAME,
                    "filterKind": PRIVACY_BLUR_FILTER_KIND,
                    "filterSettings": {
                        "resolution": self.blur_resolution,
                        "sampling": self.blur_sampling,
                        "undistort": False,
                    },
                },
            )
        if STUDIO_DIM_FILTER_NAME not in existing:
            self._obs.call(
                "CreateSourceFilter",
                {
                    "sourceName": self.source_name,
                    "filterName": STUDIO_DIM_FILTER_NAME,
                    "filterKind": STUDIO_DIM_FILTER_KIND,
                    "filterSettings": dict(self.backdrop_dim_settings),
                },
            )
        self.set_blurred(start_blurred)
        return {
            "mode": "single_capture_filter_veil",
            "source_name": self.source_name,
            "blur_resolution": self.blur_resolution,
            "blurred": self._blurred,
        }

    def set_blurred(self, enabled: bool) -> bool:
        """Toggle frosted privacy blur veil in < 1 ms without changing OBS scenes."""
        flag = bool(enabled)
        self._obs.call(
            "SetSourceFilterEnabled",
            {"sourceName": self.source_name, "filterName": PRIVACY_BLUR_FILTER_NAME, "filterEnabled": flag},
        )
        self._obs.call(
            "SetSourceFilterEnabled",
            {"sourceName": self.source_name, "filterName": STUDIO_DIM_FILTER_NAME, "filterEnabled": flag},
        )
        self._blurred = flag
        return flag

    def clear_spotlights(self) -> bool:
        """Enable full-screen frosted privacy blur veil during window transitions."""
        return self.set_blurred(True)

    def set_whitelist_rects(self, rects: Sequence[Any], *, inset_px: Optional[int] = None) -> bool:
        """Reveal crisp capture when whitelisted rects are active, or blur if empty."""
        return self.set_blurred(len(rects) == 0)

    def restore_scene(self, prev_scene_name: Optional[str] = None) -> None:
        """Ensure privacy blur filters are cleanly disabled on shutdown."""
        self.set_blurred(False)


DEFAULT_NESTED_BACKDROP_SCENE_NAME = "DCC Privacy Blurred Backdrop"
DEFAULT_TRANSITION_VEIL_SCENE_NAME = "DCC Privacy Transition Veil"
DEFAULT_TRANSITION_DURATION_MS = 240


class ObsSelectivePrivacyStage:
    """Zero-deadlock, zero-plugin **Selective Background Blur** stage using a single WGC capture.

    Unlike whole-frame blur veils (which blur everything during switches) and unlike
    dual-``monitor_capture`` scenes (which can deadlock Windows 11 OBS 32 WGC on scene
    switches), ``ObsSelectivePrivacyStage`` reuses the **single existing**
    ``monitor_capture`` input inside the active program scene via an OBS **Nested Scene**:

    - **Layer 0** (bottom): Nested scene ``"DCC Privacy Blurred Backdrop"`` containing a
      single reference to ``source_name`` (e.g. ``"Apps Only Capture"``) with
      ``PrivacyBlurScale`` (``scale_filter``, ``96x54`` bilinear) + ``StudioBackdropDim``
      (``color_filter_v2``) attached to the **nested scene** (never to the raw capture).
    - **Layers 1..N** (top): Up to ``max_spotlights`` crisp, zero-filter scene items
      referencing the same ``source_name``, dynamically cropped via
      ``SetSceneItemTransform`` to **ONLY** the whitelisted application window rectangles.

    Result: whitelisted DCC / utility windows stay **100% razor-sharp at all times**,
    while every exposed background pixel outside those windows (IDEs, terminals,
    chat notifications, window gaps, behind-switch windows) is selectively frosted-blurred.
    """

    def __init__(
        self,
        obs_client: Any,
        *,
        scene_name: Optional[str] = None,
        source_name: str = "Apps Only Capture",
        backdrop_scene_name: str = DEFAULT_NESTED_BACKDROP_SCENE_NAME,
        veil_scene_name: str = DEFAULT_TRANSITION_VEIL_SCENE_NAME,
        monitor_size: Tuple[int, int] = (2360, 1640),
        work_area: Tuple[int, int, int, int] = (0, 0, 2360, 1544),
        canvas_size: Tuple[int, int] = (1920, 1080),
        max_spotlights: int = DEFAULT_MAX_SPOTLIGHTS,
        inset_px: int = 0,
        blur_resolution: str = DEFAULT_BLUR_RESOLUTION,
        blur_sampling: str = DEFAULT_BLUR_SAMPLING,
        backdrop_dim_settings: Optional[Mapping[str, Any]] = None,
    ) -> None:
        self._obs = obs_client
        self.scene_name: Optional[str] = str(scene_name) if scene_name else None
        self.source_name = str(source_name)
        self.backdrop_scene_name = str(backdrop_scene_name)
        self.veil_scene_name = str(veil_scene_name)
        self._geom = ObsPrivacyDirector(
            obs_client,
            scene_name=self.scene_name or DEFAULT_SCENE_NAME,
            monitor_size=monitor_size,
            work_area=work_area,
            canvas_size=canvas_size,
            max_spotlights=max_spotlights,
            inset_px=inset_px,
            blur_resolution=blur_resolution,
            blur_sampling=blur_sampling,
            backdrop_dim_settings=backdrop_dim_settings,
        )
        self._backdrop_item_id: Optional[int] = None
        self._spotlight_item_ids: List[int] = []
        self._fade_transition_name: Optional[str] = None
        self._is_setup = False

    @property
    def is_setup(self) -> bool:
        return self._is_setup

    @property
    def backdrop_item_id(self) -> Optional[int]:
        return self._backdrop_item_id

    @property
    def spotlight_item_ids(self) -> List[int]:
        return list(self._spotlight_item_ids)

    def compute_spotlight_transform(
        self,
        rect: RectInput,
        *,
        inset_px: Optional[int] = None,
    ) -> Optional[Dict[str, Any]]:
        return self._geom.compute_spotlight_transform(rect, inset_px=inset_px)

    def _ensure_filter(
        self,
        target_name: str,
        filter_name: str,
        filter_kind: str,
        filter_settings: Dict[str, Any],
        existing_filters: set[str],
    ) -> None:
        if filter_name in existing_filters:
            self._obs.call(
                "SetSourceFilterSettings",
                {
                    "sourceName": target_name,
                    "filterName": filter_name,
                    "filterSettings": filter_settings,
                    "overlay": False,
                },
            )
            self._obs.call(
                "SetSourceFilterEnabled",
                {
                    "sourceName": target_name,
                    "filterName": filter_name,
                    "filterEnabled": True,
                },
            )
        else:
            self._obs.call(
                "CreateSourceFilter",
                {
                    "sourceName": target_name,
                    "filterName": filter_name,
                    "filterKind": filter_kind,
                    "filterSettings": filter_settings,
                },
            )
            existing_filters.add(filter_name)

    def setup(self) -> Dict[str, Any]:
        """Configure nested blurred backdrop + crisp spotlight slots in the active scene."""
        scene_list = self._obs.call("GetSceneList") or {}
        if not self.scene_name:
            self.scene_name = str(scene_list.get("currentProgramSceneName") or "DCC Agents Operate")
        existing_scenes = {s.get("sceneName") for s in (scene_list.get("scenes") or [])}

        # 1. Guarantee raw capture source has ZERO active privacy blur filters so spotlights are 100% crisp
        raw_flts_resp = self._obs.call("GetSourceFilterList", {"sourceName": self.source_name}) or {}
        raw_flts = {str(f["filterName"]) for f in (raw_flts_resp.get("filters") or []) if f.get("filterName")}
        for fn in (PRIVACY_BLUR_FILTER_NAME, STUDIO_DIM_FILTER_NAME):
            if fn in raw_flts:
                self._obs.call(
                    "SetSourceFilterEnabled",
                    {"sourceName": self.source_name, "filterName": fn, "filterEnabled": False},
                )

        # 2. Create/reuse nested scene wrapping the single existing WGC capture at full work-area transform
        if self.backdrop_scene_name not in existing_scenes:
            self._obs.call("CreateScene", {"sceneName": self.backdrop_scene_name})
        bg_items_resp = self._obs.call("GetSceneItemList", {"sceneName": self.backdrop_scene_name}) or {}
        bg_items = list(bg_items_resp.get("sceneItems") or [])
        bg_src = next((it for it in bg_items if it.get("sourceName") == self.source_name), None)
        if bg_src is None:
            created_bg = self._obs.call(
                "CreateSceneItem",
                {
                    "sceneName": self.backdrop_scene_name,
                    "sourceName": self.source_name,
                    "sceneItemEnabled": True,
                },
            )
            bg_src_id = int(created_bg["sceneItemId"])
        else:
            bg_src_id = int(bg_src["sceneItemId"])

        full_work_tf = self.compute_spotlight_transform(self._geom.work_area, inset_px=0)
        assert full_work_tf is not None
        self._obs.call(
            "SetSceneItemTransform",
            {
                "sceneName": self.backdrop_scene_name,
                "sceneItemId": bg_src_id,
                "sceneItemTransform": full_work_tf,
            },
        )
        self._obs.call(
            "SetSceneItemEnabled",
            {
                "sceneName": self.backdrop_scene_name,
                "sceneItemId": bg_src_id,
                "sceneItemEnabled": True,
            },
        )

        # Attach blur + dim filters strictly to the NESTED backdrop scene
        bg_flts_resp = self._obs.call("GetSourceFilterList", {"sourceName": self.backdrop_scene_name}) or {}
        bg_flts = {str(f["filterName"]) for f in (bg_flts_resp.get("filters") or []) if f.get("filterName")}
        self._ensure_filter(
            self.backdrop_scene_name,
            PRIVACY_BLUR_FILTER_NAME,
            PRIVACY_BLUR_FILTER_KIND,
            {
                "resolution": self._geom.blur_resolution,
                "sampling": self._geom.blur_sampling,
                "undistort": False,
            },
            bg_flts,
        )
        self._ensure_filter(
            self.backdrop_scene_name,
            STUDIO_DIM_FILTER_NAME,
            STUDIO_DIM_FILTER_KIND,
            dict(self._geom.backdrop_dim_settings),
            bg_flts,
        )

        # 3. Wire nested backdrop at index 0 and max_spotlights crisp items at indices 1..N in active scene
        main_items_resp = self._obs.call("GetSceneItemList", {"sceneName": self.scene_name}) or {}
        main_items = list(main_items_resp.get("sceneItems") or [])

        backdrop_item = next((it for it in main_items if it.get("sourceName") == self.backdrop_scene_name), None)
        if backdrop_item is None:
            created_bd = self._obs.call(
                "CreateSceneItem",
                {
                    "sceneName": self.scene_name,
                    "sourceName": self.backdrop_scene_name,
                    "sceneItemEnabled": True,
                },
            )
            backdrop_id = int(created_bd["sceneItemId"])
        else:
            backdrop_id = int(backdrop_item["sceneItemId"])

        crisp_ids = [int(it["sceneItemId"]) for it in main_items if it.get("sourceName") == self.source_name]
        while len(crisp_ids) < self._geom.max_spotlights:
            created_sp = self._obs.call(
                "CreateSceneItem",
                {
                    "sceneName": self.scene_name,
                    "sourceName": self.source_name,
                    "sceneItemEnabled": False,
                },
            )
            crisp_ids.append(int(created_sp["sceneItemId"]))
        crisp_ids = crisp_ids[: self._geom.max_spotlights]

        # Stretch the blurred nested scene cleanly across the full canvas at index 0
        can_w, can_h = self._geom.canvas_size
        self._obs.call(
            "SetSceneItemTransform",
            {
                "sceneName": self.scene_name,
                "sceneItemId": backdrop_id,
                "sceneItemTransform": {
                    "alignment": OBS_ALIGN_TOP_LEFT,
                    "boundsType": "OBS_BOUNDS_STRETCH",
                    "boundsAlignment": OBS_ALIGN_TOP_LEFT,
                    "boundsWidth": float(can_w),
                    "boundsHeight": float(can_h),
                    "positionX": 0.0,
                    "positionY": 0.0,
                    "rotation": 0.0,
                    "cropLeft": 0,
                    "cropTop": 0,
                    "cropRight": 0,
                    "cropBottom": 0,
                },
            },
        )
        self._obs.call(
            "SetSceneItemIndex",
            {"sceneName": self.scene_name, "sceneItemId": backdrop_id, "sceneItemIndex": 0},
        )
        self._obs.call(
            "SetSceneItemEnabled",
            {"sceneName": self.scene_name, "sceneItemId": backdrop_id, "sceneItemEnabled": True},
        )

        for idx, cid in enumerate(crisp_ids):
            self._obs.call(
                "SetSceneItemIndex",
                {"sceneName": self.scene_name, "sceneItemId": cid, "sceneItemIndex": idx + 1},
            )
            self._obs.call(
                "SetSceneItemEnabled",
                {"sceneName": self.scene_name, "sceneItemId": cid, "sceneItemEnabled": False},
            )

        # 4. Prepare full-canvas GPU Fade transition veil scene (zero extra WGC sources —
        #    reuses the exact same stretched nested blurred backdrop scene).
        if self.veil_scene_name not in existing_scenes:
            self._obs.call("CreateScene", {"sceneName": self.veil_scene_name})
        veil_items_resp = self._obs.call("GetSceneItemList", {"sceneName": self.veil_scene_name}) or {}
        veil_items = list(veil_items_resp.get("sceneItems") or [])
        veil_bd = next((it for it in veil_items if it.get("sourceName") == self.backdrop_scene_name), None)
        if veil_bd is None:
            created_vb = self._obs.call(
                "CreateSceneItem",
                {
                    "sceneName": self.veil_scene_name,
                    "sourceName": self.backdrop_scene_name,
                    "sceneItemEnabled": True,
                },
            )
            veil_bd_id = int(created_vb["sceneItemId"])
        else:
            veil_bd_id = int(veil_bd["sceneItemId"])

        full_canvas_stretch = {
            "alignment": OBS_ALIGN_TOP_LEFT,
            "boundsType": "OBS_BOUNDS_STRETCH",
            "boundsAlignment": OBS_ALIGN_TOP_LEFT,
            "boundsWidth": float(can_w),
            "boundsHeight": float(can_h),
            "positionX": 0.0,
            "positionY": 0.0,
            "rotation": 0.0,
            "cropLeft": 0,
            "cropTop": 0,
            "cropRight": 0,
            "cropBottom": 0,
        }
        self._obs.call(
            "SetSceneItemTransform",
            {
                "sceneName": self.veil_scene_name,
                "sceneItemId": veil_bd_id,
                "sceneItemTransform": full_canvas_stretch,
            },
        )
        self._obs.call(
            "SetSceneItemEnabled",
            {
                "sceneName": self.veil_scene_name,
                "sceneItemId": veil_bd_id,
                "sceneItemEnabled": True,
            },
        )

        # Discover locale-safe Fade transition name (e.g. "Fade" on EN, "淡出" on ZH)
        self._fade_transition_name = self._discover_fade_transition_name()

        self._backdrop_item_id = backdrop_id
        self._spotlight_item_ids = crisp_ids
        self._is_setup = True

        return {
            "mode": "single_wgc_nested_selective_blur",
            "scene_name": self.scene_name,
            "backdrop_scene_name": self.backdrop_scene_name,
            "veil_scene_name": self.veil_scene_name,
            "fade_transition_name": self._fade_transition_name,
            "backdrop_item_id": backdrop_id,
            "spotlight_item_ids": list(crisp_ids),
            "blur_resolution": self._geom.blur_resolution,
        }

    def _discover_fade_transition_name(self) -> Optional[str]:
        """Find OBS's built-in ``fade_transition`` name regardless of UI locale."""
        try:
            resp = self._obs.call("GetSceneTransitionList") or {}
        except Exception:
            return None
        transitions = list(resp.get("transitions") or [])
        for tr in transitions:
            if str(tr.get("transitionKind") or "") == "fade_transition" and tr.get("transitionName"):
                return str(tr["transitionName"])
        cur_name = resp.get("currentSceneTransitionName")
        return str(cur_name) if cur_name else None

    @contextlib.contextmanager
    def transition(
        self,
        *,
        duration_ms: int = DEFAULT_TRANSITION_DURATION_MS,
        settle_s: float = 0.03,
    ) -> Iterator[None]:
        """Silky-smooth GPU Fade cross-dissolve across window switches / retiling.

        Dissolves the active crisp scene into the full-canvas frosted studio
        backdrop veil, runs the caller's window layout / spotlight updates
        completely hidden behind the veil (zero window-jump flashes), and then
        smoothly dissolves back into the updated crisp scene.
        """
        if not self._is_setup or not self.scene_name:
            yield
            return

        dur_ms = max(60, int(duration_ms))
        dur_s = dur_ms / 1000.0
        fade_name = self._fade_transition_name or self._discover_fade_transition_name()
        if fade_name:
            try:
                self._obs.call("SetCurrentSceneTransition", {"transitionName": fade_name})
            except Exception:
                pass
        try:
            self._obs.call("SetCurrentSceneTransitionDuration", {"transitionDuration": dur_ms})
        except Exception:
            pass

        switched_to_veil = False
        try:
            self._obs.call("SetCurrentProgramScene", {"sceneName": self.veil_scene_name})
            switched_to_veil = True
            if dur_s + settle_s > 0:
                time.sleep(dur_s + settle_s)
        except Exception:
            switched_to_veil = False

        try:
            yield
        finally:
            if switched_to_veil:
                try:
                    self._obs.call("SetCurrentProgramScene", {"sceneName": self.scene_name})
                    if dur_s + settle_s > 0:
                        time.sleep(dur_s + settle_s)
                except Exception:
                    pass

    def set_whitelist_rects(
        self,
        rects: Sequence[RectInput],
        *,
        inset_px: Optional[int] = None,
    ) -> List[Dict[str, Any]]:
        """Render ONLY ``rects`` razor-sharp while selectively blurring all exposed background."""
        if not self._is_setup or not self.scene_name:
            raise RuntimeError("ObsSelectivePrivacyStage.setup() must be called first")

        transforms: List[Dict[str, Any]] = []
        for rect in rects:
            if len(transforms) >= len(self._spotlight_item_ids):
                break
            tf = self.compute_spotlight_transform(rect, inset_px=inset_px)
            if tf is not None:
                transforms.append(tf)

        for idx, item_id in enumerate(self._spotlight_item_ids):
            if idx < len(transforms):
                self._obs.call(
                    "SetSceneItemTransform",
                    {
                        "sceneName": self.scene_name,
                        "sceneItemId": item_id,
                        "sceneItemTransform": transforms[idx],
                    },
                )
                self._obs.call(
                    "SetSceneItemEnabled",
                    {
                        "sceneName": self.scene_name,
                        "sceneItemId": item_id,
                        "sceneItemEnabled": True,
                    },
                )
            else:
                self._obs.call(
                    "SetSceneItemEnabled",
                    {
                        "sceneName": self.scene_name,
                        "sceneItemId": item_id,
                        "sceneItemEnabled": False,
                    },
                )
        return transforms

    def clear_spotlights(self) -> List[Dict[str, Any]]:
        """Disable all crisp spotlights (blurred backdrop remains active during brief transitions)."""
        return self.set_whitelist_rects([])

    def restore_scene(self, prev_scene_name: Optional[str] = None) -> None:
        """Restore full crisp work-area capture on slot 0 and disable blurred backdrop."""
        if not self._is_setup or not self.scene_name:
            return
        full_tf = self.compute_spotlight_transform(self._geom.work_area, inset_px=0)
        if full_tf is not None and self._spotlight_item_ids:
            self._obs.call(
                "SetSceneItemTransform",
                {
                    "sceneName": self.scene_name,
                    "sceneItemId": self._spotlight_item_ids[0],
                    "sceneItemTransform": full_tf,
                },
            )
            self._obs.call(
                "SetSceneItemEnabled",
                {
                    "sceneName": self.scene_name,
                    "sceneItemId": self._spotlight_item_ids[0],
                    "sceneItemEnabled": True,
                },
            )
            for item_id in self._spotlight_item_ids[1:]:
                self._obs.call(
                    "SetSceneItemEnabled",
                    {
                        "sceneName": self.scene_name,
                        "sceneItemId": item_id,
                        "sceneItemEnabled": False,
                    },
                )
        if self._backdrop_item_id is not None:
            self._obs.call(
                "SetSceneItemEnabled",
                {
                    "sceneName": self.scene_name,
                    "sceneItemId": self._backdrop_item_id,
                    "sceneItemEnabled": False,
                },
            )
        try:
            self._obs.call("SetCurrentProgramScene", {"sceneName": self.scene_name})
        except Exception:
            pass


__all__ = [
    "DEFAULT_BACKDROP_SOURCE_NAME",
    "DEFAULT_BLUR_RESOLUTION",
    "DEFAULT_BLUR_SAMPLING",
    "DEFAULT_CRISP_SOURCE_NAME",
    "DEFAULT_DIM_FILTER_SETTINGS",
    "DEFAULT_MAX_SPOTLIGHTS",
    "DEFAULT_NESTED_BACKDROP_SCENE_NAME",
    "DEFAULT_SCENE_NAME",
    "DEFAULT_SPOTLIGHT_PREFIX",
    "DEFAULT_TRANSITION_DURATION_MS",
    "DEFAULT_TRANSITION_VEIL_SCENE_NAME",
    "OBS_ALIGN_TOP_LEFT",
    "PRIVACY_BLUR_FILTER_KIND",
    "PRIVACY_BLUR_FILTER_NAME",
    "STUDIO_DIM_FILTER_KIND",
    "STUDIO_DIM_FILTER_NAME",
    "ObsPrivacyDirector",
    "ObsSelectivePrivacyStage",
    "ObsTransitionPrivacyVeil",
    "coerce_rect",
    "parse_resolution",
]
