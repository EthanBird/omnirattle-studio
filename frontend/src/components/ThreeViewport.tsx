import React, { useEffect, useRef, useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import {
  Camera,
  Clapperboard,
  Eye,
  Film,
  Grid3x3,
  Lock,
  Maximize2,
  Minimize2,
  Pause,
  Play,
  RotateCcw,
  ShieldCheck,
  SkipBack,
  Sun,
  Target,
  X,
} from "lucide-react";
import { BobPartReport, ChoreographyMetadata } from "../types";
import { resolveArtifactUrl } from "../api/client";

export type StudioLightingPreset = "studio" | "warm_morning" | "cad_neutral";

export interface ThreeViewportProps {
  theme: "dark" | "light";
  glbUrl: string | null;
  previewImageUrl: string | null;
  contactSheetUrl: string | null;
  filmstripUrl?: string | null;
  choreography?: ChoreographyMetadata | null;
  scriptDraft?: string;
  animMp4Url: string | null;
  animGifUrl: string | null;
  parts: BobPartReport[];
  isWatertightOk: boolean;
  warningCount: number;
  frame: number;
  totalFrames: number;
  playbackSpeed?: number;
  isPlaying: boolean;
  selectedPartName: string | null;
  onTogglePlay: () => void;
  onScrubFrame: (frame: number) => void;
  onChangePlaybackSpeed?: (speed: number) => void;
  onLockHumanAnchor: () => void;
  onSelectPart: (partName: string | null) => void;
  onRequestFilmstrip?: () => void;
  onRequestLocalVideo: () => void;
  busyMedia: boolean;
}

/** Live client-side extractor for `keys(t, [(0.0, ...), (0.45, ...)])` timestamps so timeline beats update as you type. */
function extractLiveKeyframeSeconds(script?: string, fallback?: number[]): number[] {
  if (!script) return fallback || [];
  const out: number[] = [];
  const parts = script.split("keys(").slice(1);
  for (const seg of parts) {
    const b0 = seg.indexOf("[");
    const b1 = b0 >= 0 ? seg.indexOf("]", b0) : -1;
    if (b0 >= 0 && b1 > b0) {
      const body = seg.slice(b0 + 1, b1);
      const tuples = body.split("(").slice(1);
      for (const tup of tuples) {
        const first = tup.split(/[,\)]/)[0]?.trim();
        const val = Number(first);
        if (!Number.isNaN(val) && val >= 0 && val <= 600) {
          const r = Math.round(val * 1000) / 1000;
          if (!out.some((x) => Math.abs(x - r) < 1e-3)) out.push(r);
        }
      }
    }
  }
  if (out.length === 0 && fallback && fallback.length > 0) return fallback;
  return out.sort((a, b) => a - b);
}

/** Converts linear RGB [0..1] from glTF `extras` into 0..255 sRGB byte. */
function linToSrgbByte(v: number): number {
  const clamped = Math.max(0, Math.min(1, v));
  const srgb = clamped <= 0.0031308 ? clamped * 12.92 : 1.055 * Math.pow(clamped, 1 / 2.4) - 0.055;
  return Math.round(Math.max(0, Math.min(255, srgb * 255)));
}

/** Synthesizes a subtle procedural wood-grain texture for `bob_shader: "wood"` glTF materials. */
function buildProceduralWoodTexture(c1Lin: number[], c2Lin: number[]): THREE.CanvasTexture {
  const canvas = document.createElement("canvas");
  canvas.width = 256;
  canvas.height = 256;
  const ctx = canvas.getContext("2d");
  if (ctx) {
    const r1 = linToSrgbByte(c1Lin[0] ?? 0.08);
    const g1 = linToSrgbByte(c1Lin[1] ?? 0.02);
    const b1 = linToSrgbByte(c1Lin[2] ?? 0.008);
    const r2 = linToSrgbByte(c2Lin[0] ?? 0.16);
    const g2 = linToSrgbByte(c2Lin[1] ?? 0.05);
    const b2 = linToSrgbByte(c2Lin[2] ?? 0.015);
    const img = ctx.createImageData(256, 256);
    for (let y = 0; y < 256; y++) {
      for (let x = 0; x < 256; x++) {
        const u = (x - 128) / 128;
        const v = (y - 128) / 128;
        const radial = Math.hypot(u * 0.85, v * 1.15) * 14.0;
        const wobble = Math.sin(u * 7.0 + v * 4.0) * 0.65 + Math.sin(u * 23.0) * 0.12;
        const ring = 0.5 + 0.5 * Math.sin(radial + wobble);
        const fine = 0.5 + 0.5 * Math.sin(u * 95.0 + v * 12.0);
        const t = Math.max(0, Math.min(1, ring * 0.82 + fine * 0.18));
        const idx = (y * 256 + x) * 4;
        img.data[idx] = Math.round(r1 + (r2 - r1) * t);
        img.data[idx + 1] = Math.round(g1 + (g2 - g1) * t);
        img.data[idx + 2] = Math.round(b1 + (b2 - b1) * t);
        img.data[idx + 3] = 255;
      }
    }
    ctx.putImageData(img, 0, 0);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.needsUpdate = true;
  return tex;
}

/** Generates box-projected UVs when a CSG mesh from `bob` only carries POSITION + NORMAL. */
function ensureBoxProjectedUv(geom: THREE.BufferGeometry) {
  if (geom.attributes.uv) return;
  const pos = geom.attributes.position;
  const norm = geom.attributes.normal;
  if (!pos) return;
  geom.computeBoundingBox();
  const bb = geom.boundingBox;
  const sx = Math.max(0.01, (bb?.max.x ?? 1) - (bb?.min.x ?? 0));
  const sy = Math.max(0.01, (bb?.max.y ?? 1) - (bb?.min.y ?? 0));
  const sz = Math.max(0.01, (bb?.max.z ?? 1) - (bb?.min.z ?? 0));
  const uvs = new Float32Array(pos.count * 2);
  for (let i = 0; i < pos.count; i++) {
    const x = pos.getX(i);
    const y = pos.getY(i);
    const z = pos.getZ(i);
    const nx = norm ? Math.abs(norm.getX(i)) : 0;
    const ny = norm ? Math.abs(norm.getY(i)) : 1;
    const nz = norm ? Math.abs(norm.getZ(i)) : 0;
    if (ny >= nx && ny >= nz) {
      uvs[i * 2] = x / sx + 0.5;
      uvs[i * 2 + 1] = z / sz + 0.5;
    } else if (nx >= nz) {
      uvs[i * 2] = z / sz + 0.5;
      uvs[i * 2 + 1] = y / sy + 0.5;
    } else {
      uvs[i * 2] = x / sx + 0.5;
      uvs[i * 2 + 1] = y / sy + 0.5;
    }
  }
  geom.setAttribute("uv", new THREE.BufferAttribute(uvs, 2));
}

export const ThreeViewport: React.FC<ThreeViewportProps> = ({
  theme,
  glbUrl,
  previewImageUrl,
  contactSheetUrl,
  filmstripUrl,
  choreography,
  scriptDraft,
  animMp4Url,
  animGifUrl,
  parts,
  isWatertightOk,
  warningCount,
  frame,
  totalFrames,
  playbackSpeed = 1,
  isPlaying,
  selectedPartName,
  onTogglePlay,
  onScrubFrame,
  onChangePlaybackSpeed,
  onLockHumanAnchor,
  onSelectPart,
  onRequestFilmstrip,
  onRequestLocalVideo,
  busyMedia,
}) => {
  const mountRef = useRef<HTMLDivElement | null>(null);
  const rendererRef = useRef<THREE.WebGLRenderer | null>(null);
  const sceneRef = useRef<THREE.Scene | null>(null);
  const sceneGroupRef = useRef<THREE.Group | null>(null);
  const overlayGroupRef = useRef<THREE.Group | null>(null);
  const selectionBoxRef = useRef<THREE.Box3Helper | null>(null);
  const mixerRef = useRef<THREE.AnimationMixer | null>(null);
  const gltfClipsRef = useRef<THREE.AnimationClip[]>([]);
  const clipsDurationRef = useRef<number>(3.0);
  const playbackSpeedRef = useRef<number>(playbackSpeed);
  playbackSpeedRef.current = playbackSpeed;
  const isPlayingRef = useRef<boolean>(isPlaying);
  isPlayingRef.current = isPlaying;
  const frameRef = useRef<number>(frame);
  frameRef.current = frame;
  const totalFramesRef = useRef<number>(totalFrames);
  totalFramesRef.current = totalFrames;
  const cameraRef = useRef<THREE.PerspectiveCamera | null>(null);
  const controlsRef = useRef<OrbitControls | null>(null);

  const [lightingPreset, setLightingPreset] = useState<StudioLightingPreset>("studio");
  const [wireframeMode, setWireframeMode] = useState(false);
  const [showEnvelope, setShowEnvelope] = useState(false);
  const [pipMode, setPipMode] = useState<"off" | "preview" | "contact" | "filmstrip" | "video">("preview");
  const [pipExpanded, setPipExpanded] = useState(false);
  const [availableClips, setAvailableClips] = useState<string[]>([]);
  const [activeClipName, setActiveClipName] = useState<string>("__all__");
  const [meshStats, setMeshStats] = useState<{ meshes: number; triangles: number }>({
    meshes: 0,
    triangles: 0,
  });

  const resolvedGlb = resolveArtifactUrl(glbUrl);
  const resolvedPreview = resolveArtifactUrl(previewImageUrl);
  const resolvedContact = resolveArtifactUrl(contactSheetUrl);
  const resolvedFilmstrip = resolveArtifactUrl(filmstripUrl);
  const resolvedMp4 = resolveArtifactUrl(animMp4Url);
  const resolvedGif = resolveArtifactUrl(animGifUrl);

  const prevMediaKeyRef = useRef<string>(`${resolvedMp4 || ""}|${resolvedGif || ""}`);
  useEffect(() => {
    const nextKey = `${resolvedMp4 || ""}|${resolvedGif || ""}`;
    if (nextKey !== prevMediaKeyRef.current) {
      prevMediaKeyRef.current = nextKey;
      if (resolvedMp4 || resolvedGif) setPipMode("video");
    }
  }, [resolvedMp4, resolvedGif]);

  const prevFilmKeyRef = useRef<string>(resolvedFilmstrip || "");
  useEffect(() => {
    if (resolvedFilmstrip && resolvedFilmstrip !== prevFilmKeyRef.current) {
      prevFilmKeyRef.current = resolvedFilmstrip;
      setPipMode("filmstrip");
      setPipExpanded(true);
    }
  }, [resolvedFilmstrip]);

  // Initialize Physically-Calibrated PBR Studio Scene (`PMREMGenerator` + `RoomEnvironment` + `AgXToneMapping`)
  useEffect(() => {
    const container = mountRef.current;
    if (!container) return;

    const scene = new THREE.Scene();
    const bgHex =
      theme === "light"
        ? lightingPreset === "warm_morning"
          ? "#eae5dc"
          : "#e6e4dd"
        : lightingPreset === "warm_morning"
        ? "#131110"
        : "#0e0f13";
    scene.background = new THREE.Color(bgHex);
    sceneRef.current = scene;

    const camera = new THREE.PerspectiveCamera(
      38,
      Math.max(1, container.clientWidth) / Math.max(1, container.clientHeight),
      0.005,
      200
    );
    camera.position.set(0.58, 0.42, 0.68);
    cameraRef.current = camera;

    const renderer = new THREE.WebGLRenderer({
      antialias: true,
      powerPreference: "high-performance",
      preserveDrawingBuffer: true,
    });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.setSize(container.clientWidth, container.clientHeight);
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    // AgXToneMapping preserves rich celadon/gold chroma under bright speculars without white clipping!
    renderer.toneMapping =
      (THREE as any).AgXToneMapping !== undefined
        ? (THREE as any).AgXToneMapping
        : THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure =
      lightingPreset === "warm_morning"
        ? theme === "light"
          ? 0.94
          : 1.02
        : lightingPreset === "cad_neutral"
        ? 0.86
        : theme === "light"
        ? 0.88
        : 0.96;
    renderer.shadowMap.enabled = true;
    renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    container.innerHTML = "";
    container.appendChild(renderer.domElement);
    rendererRef.current = renderer;

    // Crucial for metallic gold & clearcoat ceramic: Image-Based Lighting (IBL) studio environment!
    const pmrem = new THREE.PMREMGenerator(renderer);
    pmrem.compileEquirectangularShader();
    const envRT = pmrem.fromScene(new RoomEnvironment(), 0.05);
    scene.environment = envRT.texture;
    if ("environmentIntensity" in scene) {
      (scene as any).environmentIntensity =
        lightingPreset === "cad_neutral" ? 0.58 : lightingPreset === "warm_morning" ? 0.78 : 0.68;
    }

    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    controls.dampingFactor = 0.07;
    controls.autoRotate = false;
    controls.target.set(0, 0.08, 0);
    controlsRef.current = controls;

    // Calibrated 3-Point Studio Lighting (prevents top-surface white blowout while sculpting form & shadows)
    const hemi = new THREE.HemisphereLight(
      lightingPreset === "warm_morning" ? 0xfff5e4 : 0xf4f6fa,
      theme === "light" ? 0x8d8980 : 0x26262c,
      lightingPreset === "cad_neutral" ? 0.45 : 0.24
    );
    scene.add(hemi);

    const keyLight = new THREE.DirectionalLight(
      lightingPreset === "warm_morning" ? 0xffe6c2 : 0xfffaf2,
      lightingPreset === "warm_morning" ? 1.45 : lightingPreset === "cad_neutral" ? 0.95 : 1.12
    );
    keyLight.position.set(1.4, 2.1, 1.7);
    keyLight.castShadow = true;
    keyLight.shadow.mapSize.width = 2048;
    keyLight.shadow.mapSize.height = 2048;
    keyLight.shadow.camera.near = 0.1;
    keyLight.shadow.camera.far = 12;
    keyLight.shadow.camera.left = -0.85;
    keyLight.shadow.camera.right = 0.85;
    keyLight.shadow.camera.top = 0.85;
    keyLight.shadow.camera.bottom = -0.85;
    keyLight.shadow.bias = -0.00035;
    keyLight.shadow.radius = 3.5;
    scene.add(keyLight);

    const fillLight = new THREE.DirectionalLight(0xdbeafe, 0.32);
    fillLight.position.set(-1.9, 1.1, -1.2);
    scene.add(fillLight);

    const rimLight = new THREE.DirectionalLight(0xfff1e0, 0.36);
    rimLight.position.set(-0.3, 1.5, -2.2);
    scene.add(rimLight);

    // Soft Ground Contact Shadow Catcher Plane at y = 0
    const shadowCatcher = new THREE.Mesh(
      new THREE.PlaneGeometry(6, 6),
      new THREE.ShadowMaterial({
        opacity: theme === "light" ? 0.19 : 0.38,
      })
    );
    shadowCatcher.rotation.x = -Math.PI / 2;
    shadowCatcher.position.y = 0.0002;
    shadowCatcher.receiveShadow = true;
    scene.add(shadowCatcher);

    const grid = new THREE.GridHelper(
      2.4,
      24,
      theme === "light" ? 0xc8c5bc : 0x26272e,
      theme === "light" ? 0xd9d6ce : 0x18191e
    );
    (grid.material as THREE.Material).transparent = true;
    (grid.material as THREE.Material).opacity = theme === "light" ? 0.55 : 0.65;
    scene.add(grid);

    const modelGroup = new THREE.Group();
    const overlayGroup = new THREE.Group();
    overlayGroup.visible = false;
    scene.add(modelGroup);
    scene.add(overlayGroup);
    sceneGroupRef.current = modelGroup;
    overlayGroupRef.current = overlayGroup;

    // Click-to-Select Raycasting (`@part` mention in Agent Composer)
    const raycaster = new THREE.Raycaster();
    const pointer = new THREE.Vector2();
    let downX = 0;
    let downY = 0;

    const onPointerDown = (ev: PointerEvent) => {
      downX = ev.clientX;
      downY = ev.clientY;
    };

    const onPointerUp = (ev: PointerEvent) => {
      if (Math.hypot(ev.clientX - downX, ev.clientY - downY) > 5) return;
      const rect = renderer.domElement.getBoundingClientRect();
      pointer.x = ((ev.clientX - rect.left) / rect.width) * 2 - 1;
      pointer.y = -((ev.clientY - rect.top) / rect.height) * 2 + 1;
      raycaster.setFromCamera(pointer, camera);

      const hits = raycaster.intersectObjects(modelGroup.children, true);
      if (hits.length > 0) {
        let obj: THREE.Object3D | null = hits[0].object;
        let resolvedName = obj.name || "";
        while (obj && obj !== modelGroup) {
          if (obj.name && !obj.name.startsWith("Mesh") && !obj.name.startsWith("Scene")) {
            resolvedName = obj.name;
            break;
          }
          obj = obj.parent;
        }
        onSelectPart(resolvedName || hits[0].object.name || "part_0");

        if (selectionBoxRef.current) scene.remove(selectionBoxRef.current);
        const b = new THREE.Box3().setFromObject(hits[0].object);
        const helper = new THREE.Box3Helper(b, new THREE.Color(0x10b981));
        selectionBoxRef.current = helper;
        scene.add(helper);
      } else {
        onSelectPart(null);
        if (selectionBoxRef.current) {
          scene.remove(selectionBoxRef.current);
          selectionBoxRef.current = null;
        }
      }
    };

    renderer.domElement.addEventListener("pointerdown", onPointerDown);
    renderer.domElement.addEventListener("pointerup", onPointerUp);

    let animFrameId = 0;
    const clock = new THREE.Clock();

    const renderLoop = () => {
      animFrameId = requestAnimationFrame(renderLoop);
      const dt = clock.getDelta();
      // Strictly gate AnimationMixer advancement by `isPlayingRef.current` so models stay 100% stationary when paused!
      if (isPlayingRef.current && mixerRef.current) {
        mixerRef.current.update(dt * playbackSpeedRef.current);
      }
      controls.update();
      renderer.render(scene, camera);
    };
    renderLoop();

    const ro = new ResizeObserver(() => {
      const w = Math.max(1, container.clientWidth);
      const h = Math.max(1, container.clientHeight);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
    });
    ro.observe(container);

    return () => {
      cancelAnimationFrame(animFrameId);
      ro.disconnect();
      renderer.domElement.removeEventListener("pointerdown", onPointerDown);
      renderer.domElement.removeEventListener("pointerup", onPointerUp);
      controls.dispose();
      envRT.dispose();
      pmrem.dispose();
      renderer.dispose();
    };
  }, [theme, lightingPreset]);

  useEffect(() => {
    const modelGroup = sceneGroupRef.current;
    if (!modelGroup) return;
    modelGroup.traverse((obj) => {
      if ((obj as THREE.Mesh).isMesh) {
        const mat = (obj as THREE.Mesh).material;
        if (Array.isArray(mat)) {
          mat.forEach((m: any) => {
            if ("wireframe" in m) m.wireframe = wireframeMode;
          });
        } else if (mat && "wireframe" in (mat as any)) {
          (mat as any).wireframe = wireframeMode;
        }
      }
    });
  }, [wireframeMode, resolvedGlb]);

  useEffect(() => {
    if (overlayGroupRef.current) {
      overlayGroupRef.current.visible = showEnvelope;
    }
  }, [showEnvelope]);

  const normalizedTime = totalFrames > 1 ? frame / Math.max(1, totalFrames) : 0;
  useEffect(() => {
    if (mixerRef.current && !isPlaying) {
      mixerRef.current.setTime(normalizedTime * clipsDurationRef.current);
    }
    if (sceneGroupRef.current && !mixerRef.current) {
      if (totalFrames > 1 && (isPlaying || frame > 0)) {
        sceneGroupRef.current.rotation.y = normalizedTime * Math.PI * 2;
      } else if (frame === 0) {
        sceneGroupRef.current.rotation.y = 0;
      }
    }
  }, [normalizedTime, isPlaying, frame, totalFrames]);

  // Load GLB Model + Tune `bob` PBR Materials (Wood Grain Shader, Porcelain Clearcoat & Gold Reflections)
  useEffect(() => {
    const modelGroup = sceneGroupRef.current;
    const overlayGroup = overlayGroupRef.current;
    if (!modelGroup || !overlayGroup || !resolvedGlb) return;

    const loader = new GLTFLoader();
    loader.setCrossOrigin("anonymous");
    loader.load(
      resolvedGlb,
      (gltf) => {
        modelGroup.clear();
        modelGroup.rotation.set(0, 0, 0);
        overlayGroup.clear();

        const root = gltf.scene;

        // 1. Strip embedded `KHR_lights_punctual` lights exported by `bob --scene`.
        // `bob` exports path-tracer wattage (e.g. `power=180` -> `intensity=28.65` candela at 0.4m),
        // which causes severe white blowout in Three.js when stacked with our calibrated Studio + IBL rig.
        const embeddedLights: THREE.Object3D[] = [];
        const allMeshes: THREE.Mesh[] = [];
        root.traverse((obj) => {
          if ((obj as THREE.Light).isLight) {
            embeddedLights.push(obj);
          } else if ((obj as THREE.Mesh).isMesh) {
            allMeshes.push(obj as THREE.Mesh);
          }
        });
        for (const lightObj of embeddedLights) {
          lightObj.parent?.remove(lightObj);
        }

        // 2. Guard against un-prefixed CSG intermediate cutters (`default` material overlapping real parts)
        // or accidental single-material `assembly` boolean union duplicating multi-material sub-parts.
        if (allMeshes.length >= 3) {
          const meshMeta = allMeshes.map((m) => {
            const box = new THREE.Box3().setFromObject(m);
            const mat = Array.isArray(m.material) ? m.material[0] : m.material;
            const matName = (mat?.name || "").toLowerCase();
            const nodeName = (m.parent?.name || m.name || "").toLowerCase();
            return { m, box, matName, nodeName };
          });
          const distinctNamedMats = new Set(
            meshMeta.map((x) => x.matName).filter((n) => n && n !== "default")
          );
          for (const item of meshMeta) {
            if (item.box.isEmpty()) continue;
            // Hide un-prefixed CSG cutters/blanks (`default` material overlapping a styled part)
            if (item.matName === "default" && distinctNamedMats.size > 0) {
              const overlapsStyled = meshMeta.some(
                (other) =>
                  other !== item &&
                  other.matName !== "default" &&
                  !other.box.isEmpty() &&
                  item.box.intersectsBox(other.box)
              );
              if (
                overlapsStyled &&
                (item.nodeName.includes("cut") ||
                  item.nodeName.includes("void") ||
                  item.nodeName.includes("outer") ||
                  item.nodeName.includes("inner") ||
                  item.nodeName.includes("blank"))
              ) {
                item.m.visible = false;
              }
            }
            // Hide accidental `assembly` single-material boolean union that encloses >=2 distinct-material parts
            if (
              distinctNamedMats.size >= 2 &&
              (item.nodeName === "assembly" || item.nodeName === "scene_union")
            ) {
              const enclosedStyled = meshMeta.filter(
                (other) =>
                  other !== item &&
                  other.m.visible &&
                  other.matName !== "" &&
                  other.matName !== "default" &&
                  !other.box.isEmpty() &&
                  item.box.intersectsBox(other.box)
              );
              const enclosedMatSet = new Set(enclosedStyled.map((x) => x.matName));
              if (enclosedStyled.length >= 2 && enclosedMatSet.size >= 2) {
                item.m.visible = false;
              }
            }
          }
        }

        let meshes = 0;
        let tris = 0;
        root.traverse((obj) => {
          if ((obj as THREE.Mesh).isMesh && obj.visible) {
            const m = obj as THREE.Mesh;
            meshes += 1;
            m.castShadow = true;
            m.receiveShadow = true;

            if (m.geometry && !m.geometry.attributes.normal) {
              m.geometry.computeVertexNormals();
            }

            const tuneMaterial = (rawMat: THREE.Material) => {
              const std = rawMat as THREE.MeshPhysicalMaterial;
              if (!std || !("roughness" in std)) return;

              std.envMapIntensity =
                std.metalness > 0.45 ? 1.05 : 0.65;

              // Prevent mirror-like clearcoat from clipping the entire top of ceramic cups to white
              if ("clearcoat" in std && typeof std.clearcoat === "number" && std.clearcoat > 0) {
                std.clearcoat = Math.min(std.clearcoat, 0.42);
                std.clearcoatRoughness = Math.max(std.clearcoatRoughness ?? 0.05, 0.16);
              }

              // Reconstruct `bob`'s procedural wood grain shader (`extras.bob_shader === "wood"`)
              const ud = std.userData || {};
              if (ud.bob_shader === "wood" && Array.isArray(ud.bob_color) && !std.map) {
                if (m.geometry) ensureBoxProjectedUv(m.geometry);
                const woodTex = buildProceduralWoodTexture(
                  ud.bob_color,
                  Array.isArray(ud.bob_color2) ? ud.bob_color2 : ud.bob_color
                );
                const repeatScale =
                  typeof ud.bob_scale === "number" && ud.bob_scale > 0
                    ? Math.max(1, Math.min(6, 0.18 / ud.bob_scale))
                    : 2.0;
                woodTex.repeat.set(repeatScale, repeatScale);
                std.map = woodTex;
                // Avoid double-darkening since `woodTex` already encodes `bob_color`..`bob_color2`!
                std.color.setRGB(1, 1, 1);
                std.roughness = Math.max(std.roughness, 0.48);
                std.needsUpdate = true;
              }

              if (wireframeMode) {
                std.wireframe = true;
              }
            };

            if (Array.isArray(m.material)) {
              m.material.forEach(tuneMaterial);
            } else if (m.material) {
              tuneMaterial(m.material);
            }

            if (m.geometry) {
              const idxCount = m.geometry.index
                ? m.geometry.index.count
                : m.geometry.attributes.position?.count ?? 0;
              tris += Math.floor(idxCount / 3);
            }
          }
        });

        modelGroup.add(root);
        setMeshStats({ meshes, triangles: tris });

        const rawBox = new THREE.Box3().setFromObject(root);
        if (!rawBox.isEmpty()) {
          const rawCenter = new THREE.Vector3();
          rawBox.getCenter(rawCenter);
          // Center horizontally on X/Z and seat the base flush onto the y = 0 studio shadow catcher
          root.position.set(-rawCenter.x, -rawBox.min.y, -rawCenter.z);
          root.updateMatrixWorld(true);
        }

        const bbox = new THREE.Box3().setFromObject(root);
        if (!bbox.isEmpty()) {
          const size = new THREE.Vector3();
          const center = new THREE.Vector3();
          bbox.getSize(size);
          bbox.getCenter(center);
          const maxDim = Math.max(size.x, size.y, size.z, 0.05);
          if (cameraRef.current && controlsRef.current) {
            const aspectComp = 1 / Math.min(1, Math.max(0.55, cameraRef.current.aspect || 1));
            const dist = maxDim * 1.58 * aspectComp;
            controlsRef.current.target.copy(center);
            cameraRef.current.position.set(
              center.x + dist * 0.72,
              center.y + dist * 0.52,
              center.z + dist * 0.82
            );
            cameraRef.current.near = Math.max(0.001, maxDim * 0.002);
            cameraRef.current.far = Math.max(100, maxDim * 30);
            cameraRef.current.updateProjectionMatrix();
            controlsRef.current.update();
          }

          const helperColor = !isWatertightOk
            ? 0xef4444
            : warningCount > 0
            ? 0xf59e0b
            : 0x10b981;
          const boxHelper = new THREE.Box3Helper(bbox, new THREE.Color(helperColor));
          overlayGroup.add(boxHelper);
          overlayGroup.visible = showEnvelope;
        }

        if (gltf.animations && gltf.animations.length > 0) {
          gltfClipsRef.current = gltf.animations;
          const names = gltf.animations.map((c, i) => c.name || `clip_${i + 1}`);
          setAvailableClips(names);
          setActiveClipName("__all__");
          const mixer = new THREE.AnimationMixer(root);
          let maxDur = 0.1;
          for (const clip of gltf.animations) {
            maxDur = Math.max(maxDur, clip.duration);
            mixer.clipAction(clip).play();
          }
          clipsDurationRef.current = maxDur;
          const initNorm =
            totalFramesRef.current > 1
              ? frameRef.current / Math.max(1, totalFramesRef.current)
              : 0;
          mixer.setTime(initNorm * maxDur);
          mixerRef.current = mixer;
        } else {
          gltfClipsRef.current = [];
          setAvailableClips([]);
          mixerRef.current = null;
        }
      },
      undefined,
      (err) => console.warn("GLB load warning:", err)
    );
  }, [resolvedGlb, isWatertightOk, warningCount, theme, lightingPreset]);

  const snapView = (preset: "iso" | "front" | "right" | "top") => {
    const cam = cameraRef.current;
    const ctrl = controlsRef.current;
    const grp = sceneGroupRef.current;
    if (!cam || !ctrl || !grp) return;
    const bbox = new THREE.Box3().setFromObject(grp);
    const center = new THREE.Vector3(0, 0.1, 0);
    const size = new THREE.Vector3(0.5, 0.5, 0.5);
    if (!bbox.isEmpty()) {
      bbox.getCenter(center);
      bbox.getSize(size);
    }
    const aspectComp = 1 / Math.min(1, Math.max(0.55, cam.aspect || 1));
    const d = Math.max(size.x, size.y, size.z, 0.1) * 1.58 * aspectComp;
    ctrl.target.copy(center);
    if (preset === "front") cam.position.set(center.x, center.y + d * 0.12, center.z + d);
    else if (preset === "right") cam.position.set(center.x + d, center.y + d * 0.12, center.z);
    else if (preset === "top") cam.position.set(center.x, center.y + d * 1.25, center.z + 0.001);
    else cam.position.set(center.x + d * 0.72, center.y + d * 0.52, center.z + d * 0.82);
    ctrl.update();
  };

  const cycleLightingPreset = () => {
    setLightingPreset((prev) =>
      prev === "studio"
        ? "warm_morning"
        : prev === "warm_morning"
        ? "cad_neutral"
        : "studio"
    );
  };

  const lightingLabel =
    lightingPreset === "warm_morning"
      ? "晨光"
      : lightingPreset === "cad_neutral"
      ? "工程"
      : "棚拍";

  const captureViewportPng = () => {
    const renderer = rendererRef.current;
    const scene = sceneRef.current;
    const camera = cameraRef.current;
    if (!renderer || !scene || !camera) return;
    renderer.render(scene, camera);
    const dataUrl = renderer.domElement.toDataURL("image/png");
    const a = document.createElement("a");
    a.href = dataUrl;
    a.download = `omnirattle_viewport_${Date.now()}.png`;
    a.click();
  };

  const matchedPart = selectedPartName
    ? parts.find(
        (p) =>
          p.name === selectedPartName ||
          selectedPartName.toLowerCase().includes(p.name.toLowerCase())
      ) || null
    : null;

  useEffect(() => {
    const mixer = mixerRef.current;
    const clips = gltfClipsRef.current;
    if (!mixer || clips.length === 0) return;
    mixer.stopAllAction();
    let maxDur = 0.1;
    for (let i = 0; i < clips.length; i++) {
      const c = clips[i];
      const cname = c.name || `clip_${i + 1}`;
      if (activeClipName === "__all__" || cname === activeClipName) {
        maxDur = Math.max(maxDur, c.duration);
        mixer.clipAction(c).reset().play();
      }
    }
    clipsDurationRef.current = maxDur;
    if (!isPlayingRef.current) {
      const curNorm =
        totalFramesRef.current > 1
          ? frameRef.current / Math.max(1, totalFramesRef.current)
          : 0;
      mixer.setTime(curNorm * maxDur);
    }
  }, [activeClipName]);

  const hasAnyPipMedia = !!(
    resolvedPreview ||
    resolvedContact ||
    resolvedFilmstrip ||
    resolvedMp4 ||
    resolvedGif
  );
  const fpsEffective = choreography?.fps || 24;
  const durationSec = Math.max(0.5, totalFrames / Math.max(1, fpsEffective));
  const keyframeBeatsSec = extractLiveKeyframeSeconds(
    scriptDraft,
    choreography?.keyframe_times_sec
  );

  return (
    <div style={{ position: "relative", width: "100%", height: "100%", overflow: "hidden" }}>
      <div ref={mountRef} style={{ width: "100%", height: "100%" }} />

      {/* Top Responsive Flex HUD: Watertight Mesh Summary + Camera/Lighting/Screenshot Pills */}
      <div
        style={{
          position: "absolute",
          top: 10,
          left: 10,
          right: 10,
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          flexWrap: "wrap",
          gap: 6,
          pointerEvents: "none",
          zIndex: 4,
        }}
      >
        <div
          className="tabular"
          style={{
            display: "flex",
            alignItems: "center",
            gap: 7,
            padding: "4px 10px",
            borderRadius: 999,
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-subtle)",
            fontSize: "var(--fs-2xs)",
            color: "var(--text-secondary)",
            whiteSpace: "nowrap",
            boxShadow: "0 2px 10px rgba(0,0,0,0.08)",
          }}
        >
          <span
            style={{
              width: 6,
              height: 6,
              borderRadius: "50%",
              background: isWatertightOk ? "var(--accent-emerald)" : "var(--accent-danger)",
            }}
          />
          <span>{isWatertightOk ? "WT=ok" : "WT=NO"}</span>
          <span style={{ opacity: 0.35 }}>·</span>
          <span>{meshStats.meshes} parts</span>
          <span style={{ opacity: 0.35 }}>·</span>
          <span>{meshStats.triangles.toLocaleString()} tris</span>
        </div>

        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 2,
            padding: 3,
            borderRadius: 10,
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-subtle)",
            boxShadow: "0 2px 10px rgba(0,0,0,0.08)",
            pointerEvents: "auto",
          }}
        >
        {(["iso", "front", "right", "top"] as const).map((v) => (
          <button
            key={v}
            className="icon-btn"
            style={{ height: 24, fontSize: 11, padding: "0 7px" }}
            title={`切换至 ${v.toUpperCase()} 视角`}
            onClick={() => snapView(v)}
          >
            {v.toUpperCase()}
          </button>
        ))}
        <button
          className="icon-btn"
          style={{ height: 24, fontSize: 11, padding: "0 7px" }}
          title="切换 PBR 环境布光预设 (柔光棚拍 / 暖阳晨光 / CAD 工程检视)"
          onClick={cycleLightingPreset}
        >
          <Sun size={12.5} />
          <span>{lightingLabel}</span>
        </button>
        <button
          className={`icon-btn ${wireframeMode ? "active" : ""}`}
          style={{ height: 24, minWidth: 26, padding: "0 6px" }}
          title="切换网格拓扑线框"
          onClick={() => setWireframeMode(!wireframeMode)}
        >
          <Grid3x3 size={13} />
        </button>
        <button
          className={`icon-btn ${showEnvelope ? "active" : ""}`}
          style={{ height: 24, minWidth: 26, padding: "0 6px" }}
          title="显示水密包围盒层"
          onClick={() => setShowEnvelope(!showEnvelope)}
        >
          <ShieldCheck size={13} />
        </button>
        <button
          className="icon-btn"
          style={{ height: 24, minWidth: 26, padding: "0 6px" }}
          title="复位镜头视角"
          onClick={() => snapView("iso")}
        >
          <RotateCcw size={12.5} />
        </button>
        <button
          className="icon-btn"
          style={{ height: 24, minWidth: 26, padding: "0 6px" }}
          title="保存当前 3D 视口高清 PNG 截图"
          onClick={captureViewportPng}
        >
          <Camera size={12.5} />
        </button>
        {hasAnyPipMedia && (
          <button
            className={`icon-btn ${pipMode !== "off" ? "active" : ""}`}
            style={{ height: 24, minWidth: 26, padding: "0 6px" }}
            title="切换光追参考 / 视频画中画"
            onClick={() => setPipMode(pipMode === "off" ? "preview" : "off")}
          >
            <Eye size={13} />
          </button>
        )}
        </div>
      </div>

      {/* Selected Part Floating Chip */}
      {selectedPartName && (
        <div
          style={{
            position: "absolute",
            top: 50,
            left: 12,
            padding: "6px 11px",
            borderRadius: 10,
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-strong)",
            fontSize: "var(--fs-xs)",
            display: "flex",
            alignItems: "center",
            gap: 8,
            boxShadow: "var(--shadow-composer)",
          }}
        >
          <Target size={13} style={{ color: "var(--accent-emerald)" }} />
          <span>
            已选中 <strong>@{matchedPart?.name || selectedPartName}</strong>
            {matchedPart ? ` · ${matchedPart.material} · ${matchedPart.faces} faces` : ""}
          </span>
          <button
            className="icon-btn"
            style={{ height: 20, minWidth: 20, padding: 0 }}
            onClick={() => onSelectPart(null)}
          >
            <X size={12} />
          </button>
        </div>
      )}

      {/* Picture-in-Picture Ray-Traced GT / 4-View / GPU MP4 Video */}
      {pipMode !== "off" && hasAnyPipMedia && (
        <div
          style={{
            position: "absolute",
            bottom: 62,
            right: 14,
            width: pipExpanded ? 380 : 184,
            borderRadius: 12,
            overflow: "hidden",
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-strong)",
            boxShadow: "var(--shadow-popover)",
            transition: "width 0.18s ease",
          }}
        >
          <div
            style={{
              padding: "4px 8px",
              display: "flex",
              justifyContent: "space-between",
              alignItems: "center",
              borderBottom: "1px solid var(--border-subtle)",
              fontSize: 11,
            }}
          >
            <div style={{ display: "flex", gap: 3 }}>
              {resolvedPreview && (
                <button
                  className={`icon-btn ${pipMode === "preview" ? "active" : ""}`}
                  style={{ height: 20, fontSize: 10.5, padding: "0 6px" }}
                  onClick={() => setPipMode("preview")}
                >
                  光追
                </button>
              )}
              {resolvedContact && (
                <button
                  className={`icon-btn ${pipMode === "contact" ? "active" : ""}`}
                  style={{ height: 20, fontSize: 10.5, padding: "0 6px" }}
                  onClick={() => setPipMode("contact")}
                >
                  四视图
                </button>
              )}
              {resolvedFilmstrip && (
                <button
                  className={`icon-btn ${pipMode === "filmstrip" ? "active" : ""}`}
                  style={{ height: 20, fontSize: 10.5, padding: "0 6px" }}
                  onClick={() => setPipMode("filmstrip")}
                >
                  分镜
                </button>
              )}
              {(resolvedMp4 || resolvedGif) && (
                <button
                  className={`icon-btn ${pipMode === "video" ? "active" : ""}`}
                  style={{ height: 20, fontSize: 10.5, padding: "0 6px" }}
                  onClick={() => setPipMode("video")}
                >
                  MP4
                </button>
              )}
            </div>
            <div style={{ display: "flex", gap: 2 }}>
              <button
                className="icon-btn"
                style={{ height: 20, minWidth: 20, padding: 0 }}
                onClick={() => setPipExpanded(!pipExpanded)}
              >
                {pipExpanded ? <Minimize2 size={11} /> : <Maximize2 size={11} />}
              </button>
              <button
                className="icon-btn"
                style={{ height: 20, minWidth: 20, padding: 0 }}
                onClick={() => setPipMode("off")}
              >
                <X size={11} />
              </button>
            </div>
          </div>

          {pipMode === "preview" && resolvedPreview && (
            <img
              src={resolvedPreview}
              alt="Bob Ray-Traced Preview"
              style={{ width: "100%", display: "block", aspectRatio: "1 / 1", objectFit: "cover" }}
            />
          )}
          {pipMode === "contact" && resolvedContact && (
            <img
              src={resolvedContact}
              alt="4-View Contact Sheet"
              style={{ width: "100%", display: "block", aspectRatio: "1 / 1", objectFit: "contain" }}
            />
          )}
          {pipMode === "filmstrip" && resolvedFilmstrip && (
            <img
              src={resolvedFilmstrip}
              alt="3D Animation Choreography Filmstrip"
              style={{ width: "100%", display: "block", objectFit: "contain", background: "#0b0b0e" }}
            />
          )}
          {pipMode === "video" && resolvedMp4 && (
            <video
              key={resolvedMp4}
              src={resolvedMp4}
              controls
              autoPlay
              loop
              muted
              crossOrigin="anonymous"
              style={{ width: "100%", display: "block", aspectRatio: "1 / 1", background: "#000" }}
            />
          )}
          {pipMode === "video" && !resolvedMp4 && resolvedGif && (
            <img
              src={resolvedGif}
              alt="Animated GIF"
              style={{ width: "100%", display: "block", aspectRatio: "1 / 1", objectFit: "cover" }}
            />
          )}
        </div>
      )}

      {/* Sleek Choreography Timeline Bar with Keyframe Beat Markers, Clip Switcher, Speed & Filmstrip */}
      <div
        style={{
          position: "absolute",
          bottom: 12,
          left: 14,
          right: 14,
          minHeight: 40,
          padding: "4px 12px",
          borderRadius: 12,
          background: "var(--bg-elevated)",
          border: "1px solid var(--border-subtle)",
          display: "flex",
          alignItems: "center",
          gap: 8,
          boxShadow: "var(--shadow-composer)",
        }}
      >
        <button
          className={`icon-btn ${isPlaying ? "active" : ""}`}
          style={{ height: 26, minWidth: 26, padding: 0 }}
          disabled={totalFrames <= 1 && availableClips.length === 0}
          onClick={onTogglePlay}
          title={
            totalFrames <= 1 && availableClips.length === 0
              ? "当前为静态 3D 模型（拖拽鼠标自由观察，无需旋转动画）"
              : isPlaying
              ? "暂停动画 (冻结当前姿态)"
              : "播放动画时间轴"
          }
        >
          {isPlaying ? <Pause size={14} /> : <Play size={14} />}
        </button>

        <button
          className="icon-btn"
          style={{ height: 26, minWidth: 24, padding: 0 }}
          disabled={frame === 0 && !isPlaying}
          onClick={() => onScrubFrame(0)}
          title="停止并复位至第 0 帧静止姿态"
        >
          <SkipBack size={13} />
        </button>

        <span
          className="mono tabular"
          style={{ fontSize: 11, color: "var(--text-secondary)", minWidth: 88 }}
          title={
            totalFrames <= 1 && availableClips.length === 0
              ? "静态 3D 场景 (frames=1)"
              : `帧率 ${fpsEffective} FPS · 时长 ${durationSec.toFixed(2)}s`
          }
        >
          {totalFrames <= 1 && availableClips.length === 0
            ? "静态 · 0.0s"
            : `${frame}/${totalFrames} · ${(frame / Math.max(1, fpsEffective)).toFixed(1)}s`}
        </span>

        {availableClips.length > 1 && (
          <select
            className="form-select"
            style={{ height: 25, width: 92, padding: "0 6px", fontSize: 11 }}
            value={activeClipName}
            title="切换 glTF 骨骼动作片段 (clips)"
            onChange={(e) => setActiveClipName(e.target.value)}
          >
            <option value="__all__">全部片段</option>
            {availableClips.map((cn) => (
              <option key={cn} value={cn}>
                {cn}
              </option>
            ))}
          </select>
        )}

        {/* Scrubber with Clickable Keyframe Beat Diamonds (`keys(t, [...])`) */}
        <div style={{ position: "relative", flex: 1, display: "flex", alignItems: "center" }}>
          <input
            type="range"
            min={0}
            max={totalFrames}
            value={frame}
            onChange={(e) => onScrubFrame(Number(e.target.value))}
            style={{ width: "100%", accentColor: "var(--text-primary)", cursor: "pointer" }}
          />
          {keyframeBeatsSec.map((ts, idx) => {
            const pct = Math.max(0, Math.min(100, (ts / durationSec) * 100));
            const kfFrame = Math.min(
              totalFrames,
              Math.max(0, Math.round((ts / durationSec) * totalFrames))
            );
            return (
              <button
                key={`${ts}_${idx}`}
                onClick={() => onScrubFrame(kfFrame)}
                title={`跳转至关键帧 t=${ts}s (第 ${kfFrame} 帧)`}
                style={{
                  position: "absolute",
                  left: `calc(${pct}% - 4px)`,
                  top: -3,
                  width: 7,
                  height: 7,
                  padding: 0,
                  border: "1px solid var(--bg-elevated)",
                  background: "var(--accent-amber)",
                  transform: "rotate(45deg)",
                  cursor: "pointer",
                  borderRadius: 1,
                }}
              />
            );
          })}
        </div>

        {onChangePlaybackSpeed && (
          <button
            className="icon-btn mono tabular"
            style={{ height: 25, padding: "0 6px", fontSize: 10.5 }}
            title="切换动画预览倍速"
            onClick={() => {
              const next = playbackSpeed === 1 ? 0.5 : playbackSpeed === 0.5 ? 2 : 1;
              onChangePlaybackSpeed(next);
            }}
          >
            {playbackSpeed}x
          </button>
        )}

        <button
          className="icon-btn"
          style={{ height: 26, fontSize: 11.5, padding: "0 7px" }}
          title="锁定当前帧为抗压缩 HumanAnchor"
          onClick={onLockHumanAnchor}
        >
          <Lock size={12} />
          <span>锚点</span>
        </button>

        {onRequestFilmstrip && (
          <button
            className="icon-btn"
            disabled={busyMedia}
            style={{ height: 26, fontSize: 11.5, padding: "0 7px" }}
            title="渲染 6 帧 3x2 动画分镜条 (Filmstrip) 并执行连续运动碰撞审计"
            onClick={onRequestFilmstrip}
          >
            <Clapperboard size={12.5} />
            <span>分镜条</span>
          </button>
        )}

        <button
          className="icon-btn"
          disabled={busyMedia}
          style={{ height: 26, fontSize: 11.5, padding: "0 7px" }}
          title="调用本机 RTX Bob-GPU + FFmpeg 渲染 MP4 动画"
          onClick={onRequestLocalVideo}
        >
          <Film size={13} />
          <span>{busyMedia ? "渲染中…" : "渲染 MP4"}</span>
        </button>
      </div>
    </div>
  );
};
