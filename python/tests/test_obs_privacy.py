"""Unit tests for agent_buddy.obs_privacy (Zero-Plugin OBS Whitelist Privacy Blur)."""

from __future__ import annotations

import math
import sys
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

import unittest

# Allow direct execution from repo root or python/
_PY_ROOT = str(Path(__file__).resolve().parents[1])
if _PY_ROOT not in sys.path:
    sys.path.insert(0, _PY_ROOT)

from agent_buddy.obs_privacy import (  # noqa: E402
    DEFAULT_BACKDROP_SOURCE_NAME,
    DEFAULT_CRISP_SOURCE_NAME,
    DEFAULT_DIM_FILTER_SETTINGS,
    DEFAULT_NESTED_BACKDROP_SCENE_NAME,
    DEFAULT_SCENE_NAME,
    DEFAULT_TRANSITION_VEIL_SCENE_NAME,
    OBS_ALIGN_TOP_LEFT,
    PRIVACY_BLUR_FILTER_KIND,
    PRIVACY_BLUR_FILTER_NAME,
    STUDIO_DIM_FILTER_KIND,
    STUDIO_DIM_FILTER_NAME,
    ObsPrivacyDirector,
    ObsSelectivePrivacyStage,
    coerce_rect,
    parse_resolution,
)


class FakeObsWsV5:
    """In-memory stateful OBS WebSocket v5 double for deterministic tests."""

    def __init__(
        self,
        *,
        initial_scene: str = "DCC Agents Operate",
        monitor_items: Optional[List[Dict[str, Any]]] = None,
    ) -> None:
        self.calls: List[Tuple[str, Optional[Dict[str, Any]]]] = []
        self.current_scene: str = initial_scene
        self.scenes: Dict[str, List[Dict[str, Any]]] = {initial_scene: []}
        self.inputs: Dict[str, Dict[str, Any]] = {}
        self.filters: Dict[str, Dict[str, Dict[str, Any]]] = {}
        self.current_transition: str = "淡出"
        self.transition_duration: int = 300
        self.transitions: List[Dict[str, Any]] = [
            {"transitionName": "切出", "transitionKind": "cut_transition"},
            {"transitionName": "淡出", "transitionKind": "fade_transition"},
        ]
        self._next_item_id = 100
        self.monitor_items = (
            monitor_items
            if monitor_items is not None
            else [
                {"itemName": "Dummy", "itemValue": "DUMMY", "itemEnabled": True},
                {"itemName": "Disabled Display", "itemValue": "MON_OFF", "itemEnabled": False},
                {"itemName": "Primary 2360x1640", "itemValue": r"\\?\DISPLAY#PRIMARY#0", "itemEnabled": True},
            ]
        )

    def _find_item(self, scene_name: str, item_id: int) -> Dict[str, Any]:
        for item in self.scenes[scene_name]:
            if item["sceneItemId"] == item_id:
                return item
        raise KeyError(f"sceneItemId {item_id} not in {scene_name}")

    def call(self, request_type: str, request_data: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        data = dict(request_data or {})
        self.calls.append((request_type, data))

        if request_type == "GetSceneList":
            return {
                "currentProgramSceneName": self.current_scene,
                "scenes": [
                    {"sceneIndex": i, "sceneName": name}
                    for i, name in enumerate(self.scenes)
                ],
            }
        if request_type == "CreateScene":
            name = data["sceneName"]
            if name in self.scenes:
                raise RuntimeError(f"Scene already exists: {name}")
            self.scenes[name] = []
            return {}
        if request_type == "SetCurrentProgramScene":
            name = data["sceneName"]
            if name not in self.scenes:
                raise RuntimeError(f"Scene not found: {name}")
            self.current_scene = name
            return {}
        if request_type == "GetSceneTransitionList":
            return {
                "currentSceneTransitionName": self.current_transition,
                "transitions": [dict(t) for t in self.transitions],
            }
        if request_type == "SetCurrentSceneTransition":
            self.current_transition = str(data["transitionName"])
            return {}
        if request_type == "SetCurrentSceneTransitionDuration":
            self.transition_duration = int(data["transitionDuration"])
            return {}
        if request_type == "GetInputList":
            return {
                "inputs": [
                    {"inputName": name, "inputKind": meta["inputKind"]}
                    for name, meta in self.inputs.items()
                ]
            }
        if request_type == "GetSceneItemList":
            scene = data["sceneName"]
            return {"sceneItems": [dict(it) for it in self.scenes[scene]]}
        if request_type == "CreateInput":
            name = data["inputName"]
            if name in self.inputs:
                raise RuntimeError(f"Input already exists: {name}")
            self.inputs[name] = {
                "inputKind": data["inputKind"],
                "inputSettings": dict(data.get("inputSettings") or {}),
            }
            self.filters.setdefault(name, {})
            item_id = self._next_item_id
            self._next_item_id += 1
            self.scenes[data["sceneName"]].append(
                {
                    "sceneItemId": item_id,
                    "sourceName": name,
                    "sceneItemEnabled": bool(data.get("sceneItemEnabled", True)),
                    "sceneItemTransform": {},
                }
            )
            return {"sceneItemId": item_id}
        if request_type == "CreateSceneItem":
            name = data["sourceName"]
            if name not in self.inputs and name not in self.scenes:
                raise RuntimeError(f"Source does not exist: {name}")
            item_id = self._next_item_id
            self._next_item_id += 1
            self.scenes[data["sceneName"]].append(
                {
                    "sceneItemId": item_id,
                    "sourceName": name,
                    "sceneItemEnabled": bool(data.get("sceneItemEnabled", True)),
                    "sceneItemTransform": {},
                }
            )
            return {"sceneItemId": item_id}
        if request_type == "GetInputPropertiesListPropertyItems":
            if data.get("propertyName") == "monitor_id":
                return {"propertyItems": list(self.monitor_items)}
            return {"propertyItems": []}
        if request_type == "SetInputSettings":
            inp = self.inputs[data["inputName"]]
            if data.get("overlay", True):
                inp["inputSettings"].update(data["inputSettings"])
            else:
                inp["inputSettings"] = dict(data["inputSettings"])
            return {}
        if request_type == "GetSourceFilterList":
            src = data["sourceName"]
            return {
                "filters": [
                    {"filterName": fn, "filterKind": meta["filterKind"], "filterEnabled": meta["enabled"]}
                    for fn, meta in self.filters.get(src, {}).items()
                ]
            }
        if request_type == "CreateSourceFilter":
            src = data["sourceName"]
            fn = data["filterName"]
            if fn in self.filters.setdefault(src, {}):
                raise RuntimeError(f"Duplicate filter: {src}/{fn}")
            self.filters[src][fn] = {
                "filterKind": data["filterKind"],
                "filterSettings": dict(data.get("filterSettings") or {}),
                "enabled": True,
            }
            return {}
        if request_type == "SetSourceFilterSettings":
            src = data["sourceName"]
            fn = data["filterName"]
            meta = self.filters[src][fn]
            if data.get("overlay", True):
                meta["filterSettings"].update(data["filterSettings"])
            else:
                meta["filterSettings"] = dict(data["filterSettings"])
            return {}
        if request_type == "SetSourceFilterEnabled":
            self.filters[data["sourceName"]][data["filterName"]]["enabled"] = bool(data["filterEnabled"])
            return {}
        if request_type == "SetSceneItemTransform":
            item = self._find_item(data["sceneName"], int(data["sceneItemId"]))
            tf = dict(data["sceneItemTransform"])
            # Mirror OBS WebSocket v5 guard: boundsWidth/Height must not be 0 when passed
            if tf.get("boundsType") == "OBS_BOUNDS_NONE":
                assert "boundsWidth" not in tf and "boundsHeight" not in tf
            item["sceneItemTransform"] = tf
            return {}
        if request_type == "SetSceneItemEnabled":
            item = self._find_item(data["sceneName"], int(data["sceneItemId"]))
            item["sceneItemEnabled"] = bool(data["sceneItemEnabled"])
            return {}
        if request_type == "SetSceneItemIndex":
            items = self.scenes[data["sceneName"]]
            idx_cur = next(i for i, it in enumerate(items) if it["sceneItemId"] == int(data["sceneItemId"]))
            item = items.pop(idx_cur)
            target_idx = max(0, min(len(items), int(data["sceneItemIndex"])))
            items.insert(target_idx, item)
            return {}
        raise AssertionError(f"Unhandled OBS request in fake: {request_type}")


class TestObsPrivacy(unittest.TestCase):
    def test_parse_resolution_valid_and_invalid(self) -> None:
        assert parse_resolution("96x54") == (96, 54)
        assert parse_resolution("128X72") == (128, 72)
        for bad in ("96", "0x54", "-10x54", "axb", ""):
            with self.assertRaises(ValueError):
                parse_resolution(bad)

    def test_coerce_rect_formats(self) -> None:
        assert coerce_rect((10, 20, 300, 400)) == (10.0, 20.0, 300.0, 400.0)
        assert coerce_rect([1, 2, 3, 4]) == (1.0, 2.0, 3.0, 4.0)
        assert coerce_rect({"x": 5, "y": 6, "width": 70, "height": 80}) == (5.0, 6.0, 70.0, 80.0)
        assert coerce_rect({"x": 5, "y": 6, "w": 70, "h": 80}) == (5.0, 6.0, 70.0, 80.0)
        with self.assertRaises(ValueError):
            coerce_rect((1, 2, 3))  # type: ignore[arg-type]
        with self.assertRaises(ValueError):
            coerce_rect({"x": 0})

    def test_constructor_validation(self) -> None:
        obs = FakeObsWsV5()
        with self.assertRaises(ValueError):
            ObsPrivacyDirector(obs, monitor_size=(0, 1080))
        with self.assertRaises(ValueError):
            ObsPrivacyDirector(obs, work_area=(0, 0, 0, 1000))
        with self.assertRaises(ValueError):
            ObsPrivacyDirector(obs, canvas_size=(1920, -1))
        with self.assertRaises(ValueError):
            ObsPrivacyDirector(obs, max_spotlights=0)
        with self.assertRaises(ValueError):
            ObsPrivacyDirector(obs, inset_px=-2)
        with self.assertRaises(ValueError):
            ObsPrivacyDirector(obs, blur_resolution="bad")

    def test_backdrop_transform_crops_taskbar_in_scaled_space(self) -> None:
        director = ObsPrivacyDirector(
            FakeObsWsV5(),
            monitor_size=(2360, 1640),
            work_area=(0, 0, 2360, 1544),
            canvas_size=(1920, 1080),
            blur_resolution="96x54",
        )
        tf = director.compute_backdrop_transform()
        assert tf["alignment"] == OBS_ALIGN_TOP_LEFT
        assert tf["boundsType"] == "OBS_BOUNDS_STRETCH"
        assert tf["boundsAlignment"] == OBS_ALIGN_TOP_LEFT
        assert tf["boundsWidth"] == 1920.0
        assert tf["boundsHeight"] == 1080.0
        assert tf["positionX"] == 0.0
        assert tf["positionY"] == 0.0
        assert tf["cropLeft"] == 0
        assert tf["cropTop"] == 0
        assert tf["cropRight"] == 0
        # 96px taskbar on 1640px monitor -> round(96 / 1640 * 54) == 3px in 96x54 space
        assert tf["cropBottom"] == 3

    def test_spotlight_fullscreen_matches_canvas_pixel_for_pixel(self) -> None:
        director = ObsPrivacyDirector(
            FakeObsWsV5(),
            monitor_size=(2360, 1640),
            work_area=(0, 0, 2360, 1544),
            canvas_size=(1920, 1080),
        )
        tf = director.compute_spotlight_transform((0, 0, 2360, 1544))
        assert tf is not None
        assert tf["alignment"] == OBS_ALIGN_TOP_LEFT
        assert tf["boundsType"] == "OBS_BOUNDS_NONE"
        assert tf["cropLeft"] == 0
        assert tf["cropTop"] == 0
        assert tf["cropRight"] == 0
        assert tf["cropBottom"] == 96
        self.assertAlmostEqual(tf["positionX"], 0.0)
        self.assertAlmostEqual(tf["positionY"], 0.0)
        self.assertAlmostEqual(tf["scaleX"], 1920.0 / 2360.0)
        self.assertAlmostEqual(tf["scaleY"], 1080.0 / 1544.0)

        rendered_w = (2360 - tf["cropLeft"] - tf["cropRight"]) * tf["scaleX"]
        rendered_h = (1640 - tf["cropTop"] - tf["cropBottom"]) * tf["scaleY"]
        self.assertAlmostEqual(rendered_w, 1920.0)
        self.assertAlmostEqual(rendered_h, 1080.0)

    def test_spotlight_2x2_quadrants_align_seamlessly(self) -> None:
        director = ObsPrivacyDirector(
            FakeObsWsV5(),
            monitor_size=(2360, 1640),
            work_area=(0, 0, 2360, 1544),
            canvas_size=(1920, 1080),
        )
        quads = [
            ((0, 0, 1180, 772), (0.0, 0.0, 960.0, 540.0), (0, 0, 1180, 868)),
            ((1180, 0, 1180, 772), (960.0, 0.0, 960.0, 540.0), (1180, 0, 0, 868)),
            ((0, 772, 1180, 772), (0.0, 540.0, 960.0, 540.0), (0, 772, 1180, 96)),
            ((1180, 772, 1180, 772), (960.0, 540.0, 960.0, 540.0), (1180, 772, 0, 96)),
        ]
        for rect, (ex_x, ex_y, ex_w, ex_h), (cl, ct, cr, cb) in quads:
            tf = director.compute_spotlight_transform(rect)
            assert tf is not None
            assert (tf["cropLeft"], tf["cropTop"], tf["cropRight"], tf["cropBottom"]) == (cl, ct, cr, cb)
            self.assertAlmostEqual(tf["positionX"], ex_x)
            self.assertAlmostEqual(tf["positionY"], ex_y)
            rendered_w = (2360 - cl - cr) * tf["scaleX"]
            rendered_h = (1640 - ct - cb) * tf["scaleY"]
            self.assertAlmostEqual(rendered_w, ex_w)
            self.assertAlmostEqual(rendered_h, ex_h)

    def test_spotlight_inset_px_preserves_zero_drift_alignment(self) -> None:
        director = ObsPrivacyDirector(
            FakeObsWsV5(),
            monitor_size=(2360, 1640),
            work_area=(0, 0, 2360, 1544),
            canvas_size=(1920, 1080),
            inset_px=4,
        )
        rect = (560, 382, 1240, 780)
        tf = director.compute_spotlight_transform(rect)
        assert tf is not None
        # Physical box trimmed inward by 4px on every edge: [564, 1796] x [386, 1158]
        assert tf["cropLeft"] == 564
        assert tf["cropTop"] == 386
        assert tf["cropRight"] == 2360 - 1796
        assert tf["cropBottom"] == 1640 - 1158
        self.assertAlmostEqual(tf["positionX"], 564 * (1920.0 / 2360.0))
        self.assertAlmostEqual(tf["positionY"], 386 * (1080.0 / 1544.0))

        # Per-call override works without mutating default
        tf_zero = director.compute_spotlight_transform(rect, inset_px=0)
        assert tf_zero is not None
        assert tf_zero["cropLeft"] == 560
        assert tf_zero["cropTop"] == 382

    def test_spotlight_clamps_overflow_and_never_leaks_taskbar(self) -> None:
        director = ObsPrivacyDirector(
            FakeObsWsV5(),
            monitor_size=(2360, 1640),
            work_area=(0, 0, 2360, 1544),
            canvas_size=(1920, 1080),
        )
        # Typical Win32 maximized rect with -8px DWM frame overflow + taskbar overlap
        tf = director.compute_spotlight_transform((-8, -8, 2376, 1650))
        assert tf is not None
        assert tf["cropLeft"] == 0
        assert tf["cropTop"] == 0
        assert tf["cropRight"] == 0
        assert tf["cropBottom"] == 96  # Taskbar strictly excluded!
        self.assertAlmostEqual(tf["positionX"], 0.0)
        self.assertAlmostEqual(tf["positionY"], 0.0)

    def test_spotlight_nonzero_work_area_origin(self) -> None:
        # e.g., 40px top bar + 60px left dock on 2360x1640
        director = ObsPrivacyDirector(
            FakeObsWsV5(),
            monitor_size=(2360, 1640),
            work_area=(60, 40, 2300, 1600),
            canvas_size=(1920, 1080),
        )
        tf = director.compute_spotlight_transform({"x": 60, "y": 40, "width": 1150, "height": 800})
        assert tf is not None
        self.assertAlmostEqual(tf["positionX"], 0.0)
        self.assertAlmostEqual(tf["positionY"], 0.0)
        assert tf["cropLeft"] == 60
        assert tf["cropTop"] == 40
        assert tf["cropRight"] == 2360 - (60 + 1150)
        assert tf["cropBottom"] == 1640 - (40 + 800)
        self.assertAlmostEqual((2360 - tf["cropLeft"] - tf["cropRight"]) * tf["scaleX"], 960.0)
        self.assertAlmostEqual((1640 - tf["cropTop"] - tf["cropBottom"]) * tf["scaleY"], 540.0)

    def test_spotlight_degenerate_and_offscreen_rects_return_none(self) -> None:
        director = ObsPrivacyDirector(FakeObsWsV5(), inset_px=6)
        assert director.compute_spotlight_transform((100, 100, 0, 200)) is None
        assert director.compute_spotlight_transform((100, 100, 200, -5)) is None
        assert director.compute_spotlight_transform((2500, 100, 300, 300)) is None  # Off right
        assert director.compute_spotlight_transform((100, 1550, 300, 80)) is None  # Strictly inside taskbar
        assert director.compute_spotlight_transform((100, 100, 10, 10)) is None  # Collapsed by 6px inset
        with self.assertRaises(ValueError):
            director.compute_spotlight_transform((100, 100, 200, 200), inset_px=-1)

    def test_setup_whitelist_and_restore_full_lifecycle(self) -> None:
        obs = FakeObsWsV5(initial_scene="DCC Agents Operate")
        director = ObsPrivacyDirector(
            obs,
            scene_name=DEFAULT_SCENE_NAME,
            monitor_size=(2360, 1640),
            work_area=(0, 0, 2360, 1544),
            canvas_size=(1920, 1080),
        )

        with self.assertRaises(RuntimeError):
            director.set_whitelist_rects([(0, 0, 100, 100)])

        info = director.setup()
        assert director.is_setup is True
        assert info["scene_name"] == DEFAULT_SCENE_NAME
        assert info["previous_scene_name"] == "DCC Agents Operate"
        assert obs.current_scene == DEFAULT_SCENE_NAME
        assert len(director.spotlight_item_ids) == 5

        # Backdrop has the exact two built-in filters; Crisp capture has ZERO filters!
        bd_filters = obs.filters[DEFAULT_BACKDROP_SOURCE_NAME]
        assert list(bd_filters.keys()) == [PRIVACY_BLUR_FILTER_NAME, STUDIO_DIM_FILTER_NAME]
        assert bd_filters[PRIVACY_BLUR_FILTER_NAME]["filterKind"] == PRIVACY_BLUR_FILTER_KIND
        assert bd_filters[PRIVACY_BLUR_FILTER_NAME]["filterSettings"] == {
            "resolution": "96x54",
            "sampling": "bilinear",
            "undistort": False,
        }
        assert bd_filters[STUDIO_DIM_FILTER_NAME]["filterKind"] == STUDIO_DIM_FILTER_KIND
        assert bd_filters[STUDIO_DIM_FILTER_NAME]["filterSettings"] == DEFAULT_DIM_FILTER_SETTINGS
        assert obs.filters[DEFAULT_CRISP_SOURCE_NAME] == {}

        # Monitor ID skipped DUMMY and disabled monitor
        assert obs.inputs[DEFAULT_BACKDROP_SOURCE_NAME]["inputSettings"]["monitor_id"] == r"\\?\DISPLAY#PRIMARY#0"
        assert obs.inputs[DEFAULT_CRISP_SOURCE_NAME]["inputSettings"]["monitor_id"] == r"\\?\DISPLAY#PRIMARY#0"
        assert obs.inputs[DEFAULT_CRISP_SOURCE_NAME]["inputSettings"]["capture_cursor"] is False

        # Z-order: Backdrop at index 0 (enabled), 5 Spotlights at indices 1..5 (initially disabled)
        items = obs.scenes[DEFAULT_SCENE_NAME]
        assert len(items) == 6
        assert items[0]["sourceName"] == DEFAULT_BACKDROP_SOURCE_NAME
        assert items[0]["sceneItemEnabled"] is True
        for i in range(1, 6):
            assert items[i]["sourceName"] == DEFAULT_CRISP_SOURCE_NAME
            assert items[i]["sceneItemEnabled"] is False

        # Act 0: 5 whitelisted windows (4 DCCs + Notepad)
        act0_rects = [
            (0, 0, 1180, 772),
            (1180, 0, 1180, 772),
            (0, 772, 1180, 772),
            (1180, 772, 1180, 772),
            (560, 382, 1240, 780),
        ]
        applied = director.set_whitelist_rects(act0_rects)
        assert len(applied) == 5
        assert all(items[i]["sceneItemEnabled"] is True for i in range(1, 6))

        # Act 1: 4 windows (2x2 DCCs) -> slot 4 disabled
        applied_4 = director.set_whitelist_rects(act0_rects[:4])
        assert len(applied_4) == 4
        assert [items[i]["sceneItemEnabled"] for i in range(1, 6)] == [True, True, True, True, False]

        # Acts 2-5: 1 fullscreen app -> slots 1..4 disabled
        applied_1 = director.set_whitelist_rects([(0, 0, 2360, 1544)])
        assert len(applied_1) == 1
        assert [items[i]["sceneItemEnabled"] for i in range(1, 6)] == [True, False, False, False, False]

        # Clear spotlights -> full frosted privacy shield
        assert director.clear_spotlights() == []
        assert [items[i]["sceneItemEnabled"] for i in range(1, 6)] == [False, False, False, False, False]
        assert items[0]["sceneItemEnabled"] is True

        # Restore previous scene
        restored = director.restore_scene()
        assert restored == "DCC Agents Operate"
        assert obs.current_scene == "DCC Agents Operate"

    def test_setup_is_idempotent_and_disables_unmanaged_items(self) -> None:
        obs = FakeObsWsV5(initial_scene="Main")
        director = ObsPrivacyDirector(obs)
        first = director.setup()

        # Inject a stray item into the privacy scene to verify setup disables it
        obs.inputs["StrayWindow"] = {"inputKind": "window_capture", "inputSettings": {}}
        stray = obs.call(
            "CreateSceneItem",
            {"sceneName": DEFAULT_SCENE_NAME, "sourceName": "StrayWindow", "sceneItemEnabled": True},
        )

        second = director.setup()
        assert second["backdrop_item_id"] == first["backdrop_item_id"]
        assert second["spotlight_item_ids"] == first["spotlight_item_ids"]
        stray_item = obs._find_item(DEFAULT_SCENE_NAME, stray["sceneItemId"])
        assert stray_item["sceneItemEnabled"] is False

    def test_unshared_spotlight_inputs_mode_and_context_manager(self) -> None:
        obs = FakeObsWsV5(initial_scene="Original")
        with ObsPrivacyDirector(obs, max_spotlights=3, share_crisp_source=False) as director:
            assert obs.current_scene == DEFAULT_SCENE_NAME
            assert len(director.spotlight_item_ids) == 3
            for idx in range(3):
                name = f"Spotlight_{idx}"
                assert name in obs.inputs
                assert obs.filters[name] == {}
            # Passing more than max_spotlights + degenerate rects skips invalid and caps cleanly
            applied = director.set_whitelist_rects(
                [
                    (0, 0, 0, 0),  # skipped
                    (0, 0, 1180, 772),
                    (1180, 0, 1180, 772),
                    (0, 772, 1180, 772),
                    (1180, 772, 1180, 772),  # capped at 3
                ]
            )
            assert len(applied) == 3
            assert math.isclose(applied[0]["positionX"], 0.0)
            assert math.isclose(applied[1]["positionX"], 960.0)
            assert math.isclose(applied[2]["positionY"], 540.0)

        assert obs.current_scene == "Original"

    def test_selective_privacy_stage_single_wgc_nested_blur_and_crisp_spotlights(self) -> None:
        """Verify ObsSelectivePrivacyStage uses ZERO extra WGC inputs and keeps whitelisted rects crisp."""
        obs = FakeObsWsV5(initial_scene="DCC Agents Operate")
        # Seed the single pre-existing WGC monitor_capture source (with leftover blur filters on it!)
        obs.call(
            "CreateInput",
            {
                "sceneName": "DCC Agents Operate",
                "inputName": "Apps Only Capture",
                "inputKind": "monitor_capture",
                "inputSettings": {"method": 2, "capture_cursor": False},
                "sceneItemEnabled": True,
            },
        )
        obs.call(
            "CreateSourceFilter",
            {
                "sourceName": "Apps Only Capture",
                "filterName": PRIVACY_BLUR_FILTER_NAME,
                "filterKind": PRIVACY_BLUR_FILTER_KIND,
                "filterSettings": {"resolution": "96x54"},
            },
        )

        stage = ObsSelectivePrivacyStage(
            obs,
            source_name="Apps Only Capture",
            monitor_size=(2360, 1640),
            work_area=(0, 0, 2360, 1544),
            canvas_size=(1920, 1080),
            max_spotlights=5,
        )
        info = stage.setup()
        assert info["mode"] == "single_wgc_nested_selective_blur"
        assert info["scene_name"] == "DCC Agents Operate"
        assert info["backdrop_scene_name"] == DEFAULT_NESTED_BACKDROP_SCENE_NAME
        # NEVER switches program scene and NEVER creates a second WGC monitor_capture input!
        assert obs.current_scene == "DCC Agents Operate"
        assert list(obs.inputs.keys()) == ["Apps Only Capture"]
        # Leftover blur filter on raw source MUST be disabled so spotlights are 100% crisp!
        assert obs.filters["Apps Only Capture"][PRIVACY_BLUR_FILTER_NAME]["enabled"] is False
        # Blur + Dim filters MUST live on the nested backdrop scene!
        assert obs.filters[DEFAULT_NESTED_BACKDROP_SCENE_NAME][PRIVACY_BLUR_FILTER_NAME]["enabled"] is True
        assert obs.filters[DEFAULT_NESTED_BACKDROP_SCENE_NAME][STUDIO_DIM_FILTER_NAME]["enabled"] is True

        # Layer 0 = nested blurred backdrop (enabled), Layers 1..5 = crisp Apps Only Capture spotlights
        items = obs.scenes["DCC Agents Operate"]
        assert items[0]["sourceName"] == DEFAULT_NESTED_BACKDROP_SCENE_NAME
        assert items[0]["sceneItemEnabled"] is True
        assert [it["sourceName"] for it in items[1:6]] == ["Apps Only Capture"] * 5

        # Selective spotlight on centered Notepad only -> 1 crisp slot enabled, 4 disabled, background blurred!
        tfs = stage.set_whitelist_rects([(560, 382, 1240, 780)])
        assert len(tfs) == 1
        assert items[0]["sceneItemEnabled"] is True
        assert [items[i]["sceneItemEnabled"] for i in range(1, 6)] == [True, False, False, False, False]

        # Selective 2x2 DCCs -> 4 crisp slots enabled, slot 5 disabled, gaps/background blurred!
        tfs4 = stage.set_whitelist_rects(
            [(0, 0, 1180, 772), (1180, 0, 1180, 772), (0, 772, 1180, 772), (1180, 772, 1180, 772)]
        )
        assert len(tfs4) == 4
        assert [items[i]["sceneItemEnabled"] for i in range(1, 6)] == [True, True, True, True, False]

        # Restore cleanly puts full work-area crisp back on slot 0 and disables backdrop
        stage.restore_scene()
        assert items[0]["sceneItemEnabled"] is False
        assert [items[i]["sceneItemEnabled"] for i in range(1, 6)] == [True, False, False, False, False]

    def test_selective_privacy_stage_smooth_gpu_fade_transition(self) -> None:
        """Verify ObsSelectivePrivacyStage.transition() discovers localized Fade and dissolves cleanly."""
        obs = FakeObsWsV5(initial_scene="DCC Agents Operate")
        obs.call(
            "CreateInput",
            {
                "sceneName": "DCC Agents Operate",
                "inputName": "Apps Only Capture",
                "inputKind": "monitor_capture",
                "inputSettings": {"method": 2, "capture_cursor": False},
                "sceneItemEnabled": True,
            },
        )
        stage = ObsSelectivePrivacyStage(obs, source_name="Apps Only Capture")
        info = stage.setup()
        assert info["veil_scene_name"] == DEFAULT_TRANSITION_VEIL_SCENE_NAME
        assert info["fade_transition_name"] == "淡出"
        assert list(obs.inputs.keys()) == ["Apps Only Capture"]

        scenes_during_body: List[str] = []
        with stage.transition(duration_ms=60, settle_s=0.0):
            scenes_during_body.append(obs.current_scene)
            stage.set_whitelist_rects([(0, 0, 2360, 1544)])

        assert scenes_during_body == [DEFAULT_TRANSITION_VEIL_SCENE_NAME]
        assert obs.current_scene == "DCC Agents Operate"
        assert obs.current_transition == "淡出"
        assert obs.transition_duration == 60
