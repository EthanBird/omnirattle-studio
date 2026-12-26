import React, { useEffect, useRef, useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { STLLoader } from "three/examples/jsm/loaders/STLLoader.js";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import { EffectComposer } from "three/examples/jsm/postprocessing/EffectComposer.js";
import { RenderPass } from "three/examples/jsm/postprocessing/RenderPass.js";
import { GTAOPass } from "three/examples/jsm/postprocessing/GTAOPass.js";
import { OutputPass } from "three/examples/jsm/postprocessing/OutputPass.js";
import {
  Box,
  Camera,
  Clapperboard,
  Columns2,
  Expand,
  Eye,
  EyeOff,
  Film,
  Grid3x3,
  Image as ImageIcon,
  Layers,
  Lock,
  Maximize2,
  Minimize2,
  Pause,
  Play,
  Printer,
  RotateCcw,
  Scissors,
  ShieldCheck,
  SkipBack,
  Sparkles,
  Sun,
  Target,
  X,
} from "lucide-react";
import {
  AssemblyManifest,
  BobPartReport,
  ChoreographyMetadata,
  PrintLayoutAndDfmReport,
} from "../types";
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
  assemblyManifest?: AssemblyManifest | null;
  printLayout?: PrintLayoutAndDfmReport | null;
  activeTargetPath?: string;
  onSelectTargetPath?: (targetPath: string) => void;
  forcedBedPlateIndex?: number | null;
  onConsumeForcedBedPlate?: () => void;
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

/** Synthesizes high-res 512px procedural wood-grain albedo + tactile pore bump map for `bob_shader: "wood"`. */
function buildProceduralWoodMaps(
  c1Lin: number[],
  c2Lin: number[]
): { map: THREE.CanvasTexture; bump: THREE.CanvasTexture } {
  const size = 512;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const bumpCanvas = document.createElement("canvas");
  bumpCanvas.width = size;
  bumpCanvas.height = size;
  const ctx = canvas.getContext("2d");
  const bctx = bumpCanvas.getContext("2d");
  if (ctx && bctx) {
    const r1 = linToSrgbByte(c1Lin[0] ?? 0.08);
    const g1 = linToSrgbByte(c1Lin[1] ?? 0.02);
    const b1 = linToSrgbByte(c1Lin[2] ?? 0.008);
    const r2 = linToSrgbByte(c2Lin[0] ?? 0.16);
    const g2 = linToSrgbByte(c2Lin[1] ?? 0.05);
    const b2 = linToSrgbByte(c2Lin[2] ?? 0.015);
    const img = ctx.createImageData(size, size);
    const bimg = bctx.createImageData(size, size);
    const half = size / 2;
    for (let y = 0; y < size; y++) {
      for (let x = 0; x < size; x++) {
        const u = (x - half) / half;
        const v = (y - half) / half;
        const radial = Math.hypot(u * 0.82, v * 1.18) * 15.0;
        const wobble =
          Math.sin(u * 6.5 + v * 4.2) * 0.68 +
          Math.sin(u * 21.0 - v * 7.0) * 0.15 +
          Math.sin(v * 43.0) * 0.05;
        const ring = 0.5 + 0.5 * Math.sin(radial + wobble);
        const fine = 0.5 + 0.5 * Math.sin(u * 135.0 + v * 16.0);
        const pore = 0.5 + 0.5 * Math.sin(u * 260.0 + Math.sin(v * 28.0) * 3.0);
        const t = Math.max(0, Math.min(1, ring * 0.78 + fine * 0.16 + pore * 0.06));
        const idx = (y * size + x) * 4;
        img.data[idx] = Math.round(r1 + (r2 - r1) * t);
        img.data[idx + 1] = Math.round(g1 + (g2 - g1) * t);
        img.data[idx + 2] = Math.round(b1 + (b2 - b1) * t);
        img.data[idx + 3] = 255;

        const bv = Math.round(115 + t * 95 + pore * 30);
        bimg.data[idx] = bv;
        bimg.data[idx + 1] = bv;
        bimg.data[idx + 2] = bv;
        bimg.data[idx + 3] = 255;
      }
    }
    ctx.putImageData(img, 0, 0);
    bctx.putImageData(bimg, 0, 0);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.anisotropy = 8;
  tex.needsUpdate = true;

  const bump = new THREE.CanvasTexture(bumpCanvas);
  bump.wrapS = THREE.RepeatWrapping;
  bump.wrapT = THREE.RepeatWrapping;
  bump.anisotropy = 8;
  bump.needsUpdate = true;
  return { map: tex, bump };
}

/** Synthesizes procedural veined marble / natural stone texture for `bob_shader: "marble" | "stone"`. */
function buildProceduralMarbleTexture(c1Lin: number[], c2Lin: number[]): THREE.CanvasTexture {
  const size = 512;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (ctx) {
    const r1 = linToSrgbByte(c1Lin[0] ?? 0.78);
    const g1 = linToSrgbByte(c1Lin[1] ?? 0.78);
    const b1 = linToSrgbByte(c1Lin[2] ?? 0.76);
    const r2 = linToSrgbByte(c2Lin[0] ?? 0.25);
    const g2 = linToSrgbByte(c2Lin[1] ?? 0.26);
    const b2 = linToSrgbByte(c2Lin[2] ?? 0.29);
    const img = ctx.createImageData(size, size);
    for (let y = 0; y < size; y++) {
      for (let x = 0; x < size; x++) {
        const u = (x / size) * Math.PI * 2;
        const v = (y / size) * Math.PI * 2;
        const turb =
          Math.sin(u * 2.0 + v * 1.5) * 1.1 +
          Math.sin(u * 4.3 - v * 3.1) * 0.55 +
          Math.sin(u * 9.1 + v * 7.7) * 0.25 +
          Math.sin(u * 18.5 - v * 14.2) * 0.12;
        const rawVein = Math.abs(Math.sin(u * 1.8 + v * 1.2 + turb * 1.65));
        const vein = Math.pow(1.0 - rawVein, 3.2);
        const softCloud = 0.5 + 0.5 * Math.sin(turb * 1.2);
        const t = Math.max(0, Math.min(1, vein * 0.78 + softCloud * 0.16));
        const idx = (y * size + x) * 4;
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
  tex.anisotropy = 8;
  tex.needsUpdate = true;
  return tex;
}

let cachedBrushedMetalMap: THREE.CanvasTexture | null = null;
function getBrushedMetalMap(): THREE.CanvasTexture {
  if (cachedBrushedMetalMap) return cachedBrushedMetalMap;
  const w = 256;
  const h = 256;
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  if (ctx) {
    const img = ctx.createImageData(w, h);
    for (let y = 0; y < h; y++) {
      // Deterministic pseudo-random horizontal streak per scanline
      const rowSeed = Math.sin(y * 127.1) * 43758.5453;
      const streak = rowSeed - Math.floor(rowSeed);
      for (let x = 0; x < w; x++) {
        const fine = 0.5 + 0.5 * Math.sin((x / w) * Math.PI * 12.0 + streak * 6.28);
        const val = Math.round(135 + (streak - 0.5) * 75 + (fine - 0.5) * 28);
        const idx = (y * w + x) * 4;
        img.data[idx] = val;
        img.data[idx + 1] = val;
        img.data[idx + 2] = val;
        img.data[idx + 3] = 255;
      }
    }
    ctx.putImageData(img, 0, 0);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.repeat.set(4, 4);
  tex.anisotropy = 8;
  tex.needsUpdate = true;
  cachedBrushedMetalMap = tex;
  return tex;
}

let cachedMatteGrainMap: THREE.CanvasTexture | null = null;
function getMatteMicroGrainMap(): THREE.CanvasTexture {
  if (cachedMatteGrainMap) return cachedMatteGrainMap;
  const s = 128;
  const canvas = document.createElement("canvas");
  canvas.width = s;
  canvas.height = s;
  const ctx = canvas.getContext("2d");
  if (ctx) {
    const img = ctx.createImageData(s, s);
    for (let y = 0; y < s; y++) {
      for (let x = 0; x < s; x++) {
        const h1 = Math.sin(x * 12.9898 + y * 78.233) * 43758.5453;
        const n = h1 - Math.floor(h1);
        const val = Math.round(118 + n * 42);
        const idx = (y * s + x) * 4;
        img.data[idx] = val;
        img.data[idx + 1] = val;
        img.data[idx + 2] = val;
        img.data[idx + 3] = 255;
      }
    }
    ctx.putImageData(img, 0, 0);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.repeat.set(10, 10);
  tex.needsUpdate = true;
  cachedMatteGrainMap = tex;
  return tex;
}

/** Builds a high-dynamic product photography softbox environment (`RoomEnvironment` + HDR area panels)
 *  so metals (brass, gold, chrome, brushed steel) and glazed ceramics exhibit path-tracer-like specular depth! */
function buildStudioSoftboxEnvironment(
  preset: StudioLightingPreset,
  theme: "dark" | "light"
): THREE.Scene {
  const envScene = new RoomEnvironment();
  const keyColor = preset === "warm_morning" ? 0xffe4bd : 0xfffaf0;
  const fillColor = preset === "cad_neutral" ? 0xf1f5f9 : 0xcbe4ff;
  const keyIntensity = preset === "warm_morning" ? 8.5 : preset === "cad_neutral" ? 5.5 : 7.2;

  const mkPanel = (
    w: number,
    h: number,
    colorHex: number,
    intensity: number,
    pos: [number, number, number],
    look: [number, number, number]
  ) => {
    const mat = new THREE.MeshBasicMaterial({
      color: new THREE.Color(colorHex).multiplyScalar(intensity),
      side: THREE.DoubleSide,
    });
    const mesh = new THREE.Mesh(new THREE.PlaneGeometry(w, h), mat);
    mesh.position.set(pos[0], pos[1], pos[2]);
    mesh.lookAt(look[0], look[1], look[2]);
    envScene.add(mesh);
  };

  // Overhead-right warm key softbox, left cool sky fill softbox, and rear rim strip light
  mkPanel(7.5, 5.5, keyColor, keyIntensity, [6.5, 8.2, 5.8], [0, 0.5, 0]);
  mkPanel(6.5, 5.0, fillColor, 3.8, [-7.5, 4.5, 3.5], [0, 0.5, 0]);
  mkPanel(8.5, 2.6, 0xfff3e0, 5.4, [-1.2, 6.2, -8.0], [0, 0.4, 0]);
  // Subtle dark studio contrast card so metallic silhouettes have crisp edge definition
  mkPanel(6.0, 5.0, theme === "light" ? 0x2c3038 : 0x0c0e13, 0.25, [8.5, 1.5, -4.5], [0, 0.4, 0]);
  return envScene;
}

interface ParsedBobSceneFraming {
  camBob?: [number, number, number];
  lookBob?: [number, number, number];
  fov?: number;
  sunBob?: [number, number, number];
}

/** Parses static `camera((x,y,z), (lx,ly,lz), fov=...)` and `world(..., sun=(sx,sy,sz))` from Bob `.pipe`
 *  so Three.js matches Bob's exact hero camera angle, focal length, and key sun shadow direction! */
function parseBobSceneFraming(script?: string): ParsedBobSceneFraming {
  if (!script) return {};
  const res: ParsedBobSceneFraming = {};
  const numRe = "[-+]?(?:\\d+\\.?\\d*|\\.\\d+)(?:[eE][-+]?\\d+)?";
  const tuple3Re = new RegExp(`\\(\\s*(${numRe})\\s*,\\s*(${numRe})\\s*,\\s*(${numRe})\\s*\\)`, "g");

  for (const rawLine of script.split("\n")) {
    const line = rawLine.split("#")[0].trim();
    if (!line) continue;
    if (line.startsWith("camera(")) {
      const tuples = Array.from(line.matchAll(tuple3Re));
      if (tuples.length >= 2) {
        const c = [Number(tuples[0][1]), Number(tuples[0][2]), Number(tuples[0][3])] as [
          number,
          number,
          number
        ];
        const l = [Number(tuples[1][1]), Number(tuples[1][2]), Number(tuples[1][3])] as [
          number,
          number,
          number
        ];
        if (c.every(Number.isFinite) && l.every(Number.isFinite)) {
          res.camBob = c;
          res.lookBob = l;
        }
      }
      const fovMatch = line.match(/fov\s*=\s*([-+]?\d+\.?\d*)/);
      if (fovMatch) {
        const fv = Number(fovMatch[1]);
        if (Number.isFinite(fv) && fv >= 12 && fv <= 95) {
          res.fov = fv;
        }
      }
    } else if (line.startsWith("world(")) {
      const sunIdx = line.indexOf("sun");
      if (sunIdx >= 0) {
        const sub = line.slice(sunIdx);
        const m = new RegExp(`\\(\\s*(${numRe})\\s*,\\s*(${numRe})\\s*,\\s*(${numRe})\\s*\\)`).exec(
          sub
        );
        if (m) {
          const s = [Number(m[1]), Number(m[2]), Number(m[3])] as [number, number, number];
          if (s.every(Number.isFinite)) {
            res.sunBob = s;
          }
        }
      }
    }
  }
  return res;
}

/** Maps Bob Z-up `(x, y, z)` coordinates to glTF / Three.js Y-up `(x, z, -y)`. */
function bobVecToThree(v: [number, number, number]): THREE.Vector3 {
  return new THREE.Vector3(v[0], v[2], -v[1]);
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
  assemblyManifest,
  printLayout,
  activeTargetPath = "scene.pipe",
  onSelectTargetPath,
  forcedBedPlateIndex,
  onConsumeForcedBedPlate,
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
  const explodeLinesGroupRef = useRef<THREE.Group | null>(null);
  const bedGroupRef = useRef<THREE.Group | null>(null);
  const gridRef = useRef<THREE.GridHelper | null>(null);
  const explodeBindingsRef = useRef<
    {
      partName: string;
      node: THREE.Object3D;
      origLocalPos: THREE.Vector3;
      localDelta: THREE.Vector3;
      worldAnchor: THREE.Vector3;
      worldDelta: THREE.Vector3;
      stage: number;
      role: string;
    }[]
  >([]);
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
  const composerRef = useRef<EffectComposer | null>(null);
  const gtaoPassRef = useRef<GTAOPass | null>(null);
  const keyLightRef = useRef<THREE.DirectionalLight | null>(null);
  const heroViewRef = useRef<{
    pos: THREE.Vector3;
    target: THREE.Vector3;
    fov: number;
  } | null>(null);
  const subjectBoxRef = useRef<THREE.Box3>(new THREE.Box3());
  const shiftOffsetRef = useRef<THREE.Vector3>(new THREE.Vector3());
  const scriptDraftRef = useRef<string | undefined>(scriptDraft);
  scriptDraftRef.current = scriptDraft;

  const [lightingPreset, setLightingPreset] = useState<StudioLightingPreset>("studio");
  const [aoEnabled, setAoEnabled] = useState<boolean>(true);
  const aoEnabledRef = useRef<boolean>(aoEnabled);
  aoEnabledRef.current = aoEnabled;
  const [canvasViewMode, setCanvasViewMode] = useState<"3d" | "split" | "raytrace" | "bed">("3d");
  const [activeBedPlate, setActiveBedPlate] = useState<number>(1);
  const [explodeOpen, setExplodeOpen] = useState<boolean>(false);
  const [explodeFactor, setExplodeFactor] = useState<number>(0);
  const [showExplodeLines, setShowExplodeLines] = useState<boolean>(true);
  const [sectionOpen, setSectionOpen] = useState<boolean>(false);
  const [sectionAxis, setSectionAxis] = useState<"z" | "y" | "x">("z");
  const [sectionPct, setSectionPct] = useState<number>(52);
  const [sectionFlip, setSectionFlip] = useState<boolean>(false);
  const [showBomPopover, setShowBomPopover] = useState<boolean>(false);
  const [onlyPrintableFilter, setOnlyPrintableFilter] = useState<boolean>(false);
  const [soloPartName, setSoloPartName] = useState<string | null>(null);
  const [hiddenParts, setHiddenParts] = useState<Record<string, boolean>>({});
  const manifestRef = useRef<AssemblyManifest | null | undefined>(assemblyManifest);
  manifestRef.current = assemblyManifest;
  const [wireframeMode, setWireframeMode] = useState(false);
  const [showEnvelope, setShowEnvelope] = useState(false);
  const [pipMode, setPipMode] = useState<"off" | "preview" | "contact" | "filmstrip" | "video">("preview");
  const [pipExpanded, setPipExpanded] = useState(false);
  const [hasHeroCamera, setHasHeroCamera] = useState(false);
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
      0.004,
      6000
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
    renderer.localClippingEnabled = true;
    container.innerHTML = "";
    container.appendChild(renderer.domElement);
    rendererRef.current = renderer;

    // High-Dynamic Product Softbox Studio Environment (`PMREMGenerator` + multi-panel softboxes)
    const pmrem = new THREE.PMREMGenerator(renderer);
    pmrem.compileEquirectangularShader();
    const studioEnvScene = buildStudioSoftboxEnvironment(lightingPreset, theme);
    const envRT = pmrem.fromScene(studioEnvScene, 0.035);
    scene.environment = envRT.texture;
    if ("environmentIntensity" in scene) {
      (scene as any).environmentIntensity =
        lightingPreset === "cad_neutral" ? 0.68 : lightingPreset === "warm_morning" ? 0.88 : 0.80;
    }

    // Post-Processing Pipeline: 4x MSAA HalfFloat HDR Target + Ground-Truth Ambient Occlusion (`GTAOPass`) + `OutputPass`
    const initW = Math.max(1, container.clientWidth);
    const initH = Math.max(1, container.clientHeight);
    const dpr = renderer.getPixelRatio();
    const msaaTarget = new THREE.WebGLRenderTarget(
      Math.max(1, Math.floor(initW * dpr)),
      Math.max(1, Math.floor(initH * dpr)),
      {
        samples: 4,
        type: THREE.HalfFloatType,
      }
    );
    const composer = new EffectComposer(renderer, msaaTarget);
    composer.setPixelRatio(dpr);
    composer.setSize(initW, initH);

    const renderPass = new RenderPass(scene, camera);
    composer.addPass(renderPass);

    const gtaoPass = new GTAOPass(scene, camera, initW, initH);
    gtaoPass.output = GTAOPass.OUTPUT.Default;
    gtaoPass.blendIntensity = theme === "light" ? 0.72 : 0.82;
    gtaoPass.updateGtaoMaterial({
      radius: 0.08,
      distanceExponent: 1.4,
      thickness: 0.45,
      scale: 1.0,
      samples: 16,
      screenSpaceRadius: false,
    });
    gtaoPass.updatePdMaterial({
      lumaPhi: 10,
      depthPhi: 2,
      normalPhi: 3.2,
      radius: 4,
      radiusExponent: 1.5,
      rings: 2,
      samples: 16,
    });
    composer.addPass(gtaoPass);

    const outputPass = new OutputPass();
    composer.addPass(outputPass);

    composerRef.current = composer;
    gtaoPassRef.current = gtaoPass;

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
    keyLight.shadow.normalBias = 0.008;
    keyLight.shadow.radius = 3.5;
    scene.add(keyLight);
    keyLightRef.current = keyLight;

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
    gridRef.current = grid;

    const modelGroup = new THREE.Group();
    const overlayGroup = new THREE.Group();
    const explodeLinesGroup = new THREE.Group();
    const bedGroup = new THREE.Group();
    bedGroup.visible = false;
    overlayGroup.visible = false;
    scene.add(modelGroup);
    scene.add(overlayGroup);
    scene.add(explodeLinesGroup);
    scene.add(bedGroup);
    sceneGroupRef.current = modelGroup;
    overlayGroupRef.current = overlayGroup;
    explodeLinesGroupRef.current = explodeLinesGroup;
    bedGroupRef.current = bedGroup;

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
      if (aoEnabledRef.current && composerRef.current) {
        composerRef.current.render(dt);
      } else {
        renderer.render(scene, camera);
      }
    };
    renderLoop();

    const ro = new ResizeObserver(() => {
      const w = Math.max(1, container.clientWidth);
      const h = Math.max(1, container.clientHeight);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
      composer.setSize(w, h);
      gtaoPass.setSize(w, h);
    });
    ro.observe(container);

    return () => {
      cancelAnimationFrame(animFrameId);
      ro.disconnect();
      renderer.domElement.removeEventListener("pointerdown", onPointerDown);
      renderer.domElement.removeEventListener("pointerup", onPointerUp);
      controls.dispose();
      composer.dispose();
      msaaTarget.dispose();
      envRT.dispose();
      pmrem.dispose();
      renderer.dispose();
      composerRef.current = null;
      gtaoPassRef.current = null;
      keyLightRef.current = null;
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

              const ud = std.userData || {};
              const matName = (std.name || "").toLowerCase();
              const shaderKind = String(ud.bob_shader || "").toLowerCase();
              const isMetallic =
                std.metalness > 0.45 ||
                matName.includes("steel") ||
                matName.includes("aluminum") ||
                matName.includes("brass") ||
                matName.includes("chrome") ||
                matName.includes("gold") ||
                matName.includes("copper");

              std.envMapIntensity = isMetallic ? 1.32 : 0.82;

              // Calibrate clearcoat so porcelain/lacquer/amber gleams cleanly without blowing out highlights
              if ("clearcoat" in std && typeof std.clearcoat === "number" && std.clearcoat > 0) {
                std.clearcoat = Math.min(std.clearcoat, 0.54);
                std.clearcoatRoughness = Math.max(std.clearcoatRoughness ?? 0.06, 0.12);
              } else if (
                (matName.includes("ceramic") || matName.includes("porcelain")) &&
                "clearcoat" in std
              ) {
                std.clearcoat = 0.42;
                std.clearcoatRoughness = 0.14;
              }

              // 1. Procedural Wood Shader (`bob_shader === "wood"` or named wood/walnut/oak)
              if (shaderKind === "wood" && Array.isArray(ud.bob_color) && !std.map) {
                if (m.geometry) ensureBoxProjectedUv(m.geometry);
                const { map: woodTex, bump: woodBump } = buildProceduralWoodMaps(
                  ud.bob_color,
                  Array.isArray(ud.bob_color2) ? ud.bob_color2 : ud.bob_color
                );
                const repeatScale =
                  typeof ud.bob_scale === "number" && ud.bob_scale > 0
                    ? Math.max(1, Math.min(6, 0.18 / ud.bob_scale))
                    : 2.0;
                woodTex.repeat.set(repeatScale, repeatScale);
                woodBump.repeat.set(repeatScale, repeatScale);
                std.map = woodTex;
                std.bumpMap = woodBump;
                std.bumpScale = 0.0011;
                std.color.setRGB(1, 1, 1);
                std.roughness = Math.max(std.roughness, 0.44);
                std.needsUpdate = true;
              }
              // 2. Procedural Veined Marble / Stone Shader (`bob_shader === "marble" | "stone" | "granite"`)
              else if (
                (shaderKind === "marble" || shaderKind === "stone" || shaderKind === "granite") &&
                Array.isArray(ud.bob_color) &&
                !std.map
              ) {
                if (m.geometry) ensureBoxProjectedUv(m.geometry);
                const marbleTex = buildProceduralMarbleTexture(
                  ud.bob_color,
                  Array.isArray(ud.bob_color2) ? ud.bob_color2 : [0.22, 0.23, 0.26]
                );
                const repeatScale =
                  typeof ud.bob_scale === "number" && ud.bob_scale > 0
                    ? Math.max(1, Math.min(5, 0.22 / ud.bob_scale))
                    : 1.6;
                marbleTex.repeat.set(repeatScale, repeatScale);
                std.map = marbleTex;
                std.color.setRGB(1, 1, 1);
                if ("clearcoat" in std && (!std.clearcoat || std.clearcoat < 0.2)) {
                  std.clearcoat = 0.24;
                  std.clearcoatRoughness = 0.18;
                }
                std.needsUpdate = true;
              }
              // 3. Brushed Anisotropic Metals (`brushed_steel`, `aluminum`, `brass`, or `bob_aniso > 0`)
              else if (
                isMetallic &&
                (matName.includes("brushed") ||
                  matName.includes("aluminum") ||
                  matName.includes("steel") ||
                  matName.includes("brass") ||
                  (typeof ud.bob_aniso === "number" && ud.bob_aniso > 0.05))
              ) {
                if (m.geometry) ensureBoxProjectedUv(m.geometry);
                const brushTex = getBrushedMetalMap();
                if (!std.bumpMap) {
                  std.bumpMap = brushTex;
                  std.bumpScale = matName.includes("chrome") ? 0.00018 : 0.00048;
                }
                if ("anisotropy" in std) {
                  (std as any).anisotropy = Math.min(
                    0.85,
                    typeof ud.bob_aniso === "number" && ud.bob_aniso > 0 ? ud.bob_aniso : 0.55
                  );
                }
                std.needsUpdate = true;
              }
              // 4. Matte Micro-Grain Silicone / Rubber / Textured 3D-Printed PETG Plastics
              else if (
                !isMetallic &&
                !std.bumpMap &&
                (matName.includes("rubber") ||
                  matName.includes("silicone") ||
                  (matName.includes("plastic") && std.roughness >= 0.36))
              ) {
                if (m.geometry) ensureBoxProjectedUv(m.geometry);
                std.bumpMap = getMatteMicroGrainMap();
                std.bumpScale = matName.includes("rubber") ? 0.00042 : 0.00025;
                if ("sheen" in std && matName.includes("rubber")) {
                  std.sheen = 0.18;
                  std.sheenRoughness = 0.72;
                }
                std.needsUpdate = true;
              }

              // Glass / Crystal / Window Panes: let studio lighting shine THROUGH windows into interior cabins
              // (instead of casting opaque metal shadows!) and render sleek real-time see-through glazing!
              const isTransmissiveGlass =
                (typeof std.transmission === "number" && std.transmission > 0.15) ||
                matName.includes("glass") ||
                matName.includes("crystal");
              if (isTransmissiveGlass) {
                m.castShadow = false;
                std.transparent = true;
                std.depthWrite = false;
                if (typeof std.transmission === "number" && std.transmission > 0.5) {
                  std.opacity = Math.min(std.opacity ?? 1.0, 0.32);
                } else {
                  std.opacity = Math.min(std.opacity ?? 1.0, 0.38);
                }
                std.roughness = Math.min(std.roughness ?? 0.05, 0.08);
                std.envMapIntensity = 1.45;
                std.needsUpdate = true;
              }

              // Boost self-illuminated OLED / LED ring parts so emissive accents match Bob's path-traced glow
              if (std.emissive && (std.emissive.r > 0.01 || std.emissive.g > 0.01 || std.emissive.b > 0.01)) {
                std.emissiveIntensity = Math.max(std.emissiveIntensity || 1.0, 1.35);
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
        const shiftOffset = new THREE.Vector3(0, 0, 0);
        if (!rawBox.isEmpty()) {
          const rawCenter = new THREE.Vector3();
          rawBox.getCenter(rawCenter);
          // Center horizontally on X/Z and seat the base flush onto the y = 0 studio shadow catcher
          shiftOffset.set(-rawCenter.x, -rawBox.min.y, -rawCenter.z);
          root.position.copy(shiftOffset);
          root.updateMatrixWorld(true);
        }
        shiftOffsetRef.current.copy(shiftOffset);

        const framing = parseBobSceneFraming(scriptDraftRef.current);

        const isBackdropNodeName = (rawName: string): boolean => {
          const low = rawName.toLowerCase();
          return (
            low.includes("skyline") ||
            low.includes("midrise") ||
            low.includes("highrise") ||
            low.includes("cityscape") ||
            low.includes("buildings") ||
            low.includes("ground") ||
            low.includes("terrain") ||
            low.includes("backdrop") ||
            low.includes("horizon") ||
            low.includes("trees") ||
            low.includes("tree_row") ||
            low.includes("ballast") ||
            low.includes("trackside") ||
            low.includes("sleepers") ||
            low.includes("rails") ||
            low.includes("catenary") ||
            low.includes("workbench_top") ||
            low.includes("esd_mat") ||
            low.includes("studio_floor")
          );
        };

        const bbox = new THREE.Box3().setFromObject(root);
        const subjectBox = new THREE.Box3();
        root.traverse((obj) => {
          if ((obj as THREE.Mesh).isMesh && obj.visible) {
            const label = `${obj.name || ""} ${obj.parent?.name || ""}`;
            if (!isBackdropNodeName(label)) {
              subjectBox.expandByObject(obj);
            }
          }
        });
        if (subjectBox.isEmpty()) {
          subjectBox.copy(bbox);
        }
        subjectBoxRef.current.copy(subjectBox);

        if (!bbox.isEmpty()) {
          const fullSize = new THREE.Vector3();
          bbox.getSize(fullSize);
          const fullMaxDim = Math.max(fullSize.x, fullSize.y, fullSize.z, 0.05);

          const size = new THREE.Vector3();
          const center = new THREE.Vector3();
          subjectBox.getSize(size);
          subjectBox.getCenter(center);
          const maxDim = Math.max(size.x, size.y, size.z, 0.05);
          const crossDim = Math.max(
            Math.min(size.x, size.z),
            size.y,
            maxDim > 40 ? Math.min(maxDim * 0.25, 18) : maxDim * 0.5,
            0.05
          );

          // Calibrate GTAO world-space occlusion radius & clip box to the primary subject scale (not 3000m ground!)
          if (gtaoPassRef.current) {
            const expandedBox = subjectBox.clone().expandByScalar(crossDim * 0.45);
            gtaoPassRef.current.setSceneClipBox(expandedBox);
            gtaoPassRef.current.updateGtaoMaterial({
              radius: Math.max(0.008, Math.min(0.32, crossDim * 0.11)),
              distanceExponent: 1.45,
              thickness: Math.max(0.015, Math.min(0.85, crossDim * 0.25)),
              scale: 1.0,
              samples: 16,
              screenSpaceRadius: false,
            });
          }

          // Align Three.js directional sun shadow angle & tight shadow bounds on the primary subject / hero focus
          const focusCenter =
            framing.lookBob ? bobVecToThree(framing.lookBob).add(shiftOffset) : center.clone();
          if (keyLightRef.current) {
            const kl = keyLightRef.current;
            const shadowHalf = Math.max(0.45, Math.min(maxDim * 1.15, Math.max(crossDim * 4.5, 42)));
            kl.shadow.camera.left = -shadowHalf;
            kl.shadow.camera.right = shadowHalf;
            kl.shadow.camera.top = shadowHalf;
            kl.shadow.camera.bottom = -shadowHalf;
            kl.shadow.camera.near = 0.1;
            kl.shadow.camera.far = Math.max(12, shadowHalf * 12);
            if (framing.sunBob) {
              const sunDir = bobVecToThree(framing.sunBob);
              // Ensure sun shines from above the horizon in Three.js Y-up
              if (sunDir.y < 0.15) sunDir.y = Math.max(0.35, Math.abs(sunDir.y));
              if (sunDir.lengthSq() > 1e-4) {
                sunDir.normalize().multiplyScalar(Math.max(2.2, shadowHalf * 3.6));
                kl.position.copy(focusCenter).add(sunDir);
                kl.target.position.copy(focusCenter);
                kl.target.updateMatrixWorld();
              }
            }
            kl.shadow.camera.updateProjectionMatrix();
          }

          if (cameraRef.current && controlsRef.current) {
            const cam = cameraRef.current;
            const ctrl = controlsRef.current;
            const aspect = cam.aspect || 1;
            const aspectComp = aspect < 1 ? 1 / Math.max(0.58, aspect) : 1;

            if (framing.camBob && framing.lookBob) {
              const heroTarget = bobVecToThree(framing.lookBob).add(shiftOffset);
              const heroPosRaw = bobVecToThree(framing.camBob).add(shiftOffset);
              const viewVec = heroPosRaw.clone().sub(heroTarget);
              if (aspectComp > 1.02) {
                viewVec.multiplyScalar(Math.min(1.35, aspectComp));
              }
              const heroPos = heroTarget.clone().add(viewVec);
              const heroFov = framing.fov || 38;
              heroViewRef.current = {
                pos: heroPos.clone(),
                target: heroTarget.clone(),
                fov: heroFov,
              };
              setHasHeroCamera(true);
              cam.fov = heroFov;
              ctrl.target.copy(heroTarget);
              cam.position.copy(heroPos);
            } else {
              heroViewRef.current = null;
              setHasHeroCamera(false);
              cam.fov = 38;
              const dist = maxDim * 1.56 * aspectComp;
              ctrl.target.copy(center);
              cam.position.set(
                center.x + dist * 0.72,
                center.y + dist * 0.50,
                center.z + dist * 0.82
              );
            }
            // Cap `cam.near <= 0.10m` so zooming close to windows or flying inside 2.8m carriages NEVER clips the near shell!
            cam.near = Math.max(0.002, Math.min(0.10, maxDim * 0.0015));
            cam.far = Math.max(250, fullMaxDim * 4.0);
            cam.updateProjectionMatrix();
            ctrl.update();
          }

          const helperColor = !isWatertightOk
            ? 0xef4444
            : warningCount > 0
            ? 0xf59e0b
            : 0x10b981;
          const boxHelper = new THREE.Box3Helper(subjectBox, new THREE.Color(helperColor));
          overlayGroup.add(boxHelper);
          overlayGroup.visible = showEnvelope;

          // Build real-time multi-stage explosion & BOM visibility bindings for every named part!
          const mParts = manifestRef.current?.parts || [];
          const manifestByName = new Map(mParts.map((mp) => [mp.name.toLowerCase(), mp]));
          const partBoxes: {
            node: THREE.Object3D;
            partName: string;
            wCenter: THREE.Vector3;
            wSize: THREE.Vector3;
          }[] = [];

          // Collect top-level named children of `root` (or individual meshes if flat)
          const resolvePartNodeName = (obj: THREE.Object3D): string => {
            let cur: THREE.Object3D | null = obj;
            let best = obj.name || "";
            while (cur && cur !== root && cur !== modelGroup) {
              if (cur.name && !cur.name.startsWith("Mesh") && !cur.name.startsWith("Scene")) {
                best = cur.name;
              }
              cur = cur.parent;
            }
            return best || obj.name || "part";
          };

          const unitNodes = new Map<THREE.Object3D, string>();
          root.traverse((obj) => {
            if ((obj as THREE.Mesh).isMesh && obj.visible) {
              // Move the highest dedicated part parent under `root` if one exists, otherwise the mesh itself
              let targetNode: THREE.Object3D = obj;
              let cur: THREE.Object3D | null = obj;
              while (cur && cur.parent && cur.parent !== root && cur.parent !== modelGroup) {
                cur = cur.parent;
              }
              if (cur && cur !== root && cur.children.length <= 4) {
                targetNode = cur;
              }
              if (!unitNodes.has(targetNode)) {
                unitNodes.set(targetNode, resolvePartNodeName(obj));
              }
            }
          });

          const coreAcc = new THREE.Vector3(0, 0, 0);
          let coreN = 0;
          unitNodes.forEach((pName, node) => {
            const pb = new THREE.Box3().setFromObject(node);
            if (pb.isEmpty()) return;
            const wc = new THREE.Vector3();
            const ws = new THREE.Vector3();
            pb.getCenter(wc);
            pb.getSize(ws);
            partBoxes.push({ node, partName: pName, wCenter: wc, wSize: ws });
            const low = pName.toLowerCase();
            const mp = manifestByName.get(low);
            const isEnv =
              mp?.role === "environment" ||
              low.includes("workbench") ||
              low.includes("table") ||
              low.includes("floor") ||
              low.includes("esd_mat");
            if (!isEnv) {
              coreAcc.add(wc);
              coreN += 1;
            }
          });
          const coreCentroid = coreN > 0 ? coreAcc.multiplyScalar(1 / coreN) : center.clone();

          const bindings: typeof explodeBindingsRef.current = [];
          for (const item of partBoxes) {
            const low = item.partName.toLowerCase();
            const mp = manifestByName.get(low);
            const role =
              mp?.role ||
              (low.includes("workbench") || low.includes("table") || low.includes("esd_mat")
                ? "environment"
                : "printable");
            let worldDelta: THREE.Vector3;
            let stage = mp?.explode_stage ?? (role === "environment" ? 0 : 1);

            if (mp && Array.isArray(mp.explode_dir) && mp.explode_distance_m > 0) {
              worldDelta = bobVecToThree(mp.explode_dir)
                .normalize()
                .multiplyScalar(mp.explode_distance_m);
            } else if (role === "environment") {
              worldDelta = new THREE.Vector3(0, -maxDim * 0.08, 0);
              stage = 0;
            } else {
              const dir = item.wCenter.clone().sub(coreCentroid);
              dir.y = Math.max(0.03, dir.y) + maxDim * 0.14;
              if (dir.lengthSq() < 1e-6) dir.set(0, 1, 0);
              const dist = Math.min(maxDim * 0.72, Math.max(0.05, dir.length() * 0.85));
              worldDelta = dir.normalize().multiplyScalar(dist);
              if (low.includes("bolt") || low.includes("pin") || low.includes("cap")) {
                stage = 3;
              } else if (low.includes("nema") || low.includes("motor") || low.includes("gear")) {
                stage = 2;
              }
            }

            // Convert world translation delta into `item.node.parent`'s local coordinate space
            const parentObj = item.node.parent || root;
            parentObj.updateWorldMatrix(true, false);
            const invParentMat = parentObj.matrixWorld.clone().invert();
            const p0Local = item.wCenter.clone().applyMatrix4(invParentMat);
            const p1Local = item.wCenter.clone().add(worldDelta).applyMatrix4(invParentMat);
            const localDelta = p1Local.sub(p0Local);

            bindings.push({
              partName: item.partName,
              node: item.node,
              origLocalPos: item.node.position.clone(),
              localDelta,
              worldAnchor: item.wCenter.clone(),
              worldDelta,
              stage,
              role,
            });
          }
          explodeBindingsRef.current = bindings;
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

  const focusCameraOnPart = (partName: string, enterInterior: boolean) => {
    const cam = cameraRef.current;
    const ctrl = controlsRef.current;
    const grp = sceneGroupRef.current;
    if (!cam || !ctrl || !grp) return;
    let targetBox = new THREE.Box3();
    grp.traverse((obj) => {
      if ((obj as THREE.Mesh).isMesh && (obj.name === partName || obj.parent?.name === partName)) {
        targetBox.expandByObject(obj);
      }
    });
    if (targetBox.isEmpty()) {
      const rep = parts.find((p) => p.name === partName);
      if (rep) {
        // Bob Z-up `[x, y, z]` -> Three.js Y-up `[x, z, -y]` + root shiftOffset
        const min3 = new THREE.Vector3(rep.bbox_min[0], rep.bbox_min[2], -rep.bbox_max[1]).add(
          shiftOffsetRef.current
        );
        const max3 = new THREE.Vector3(rep.bbox_max[0], rep.bbox_max[2], -rep.bbox_min[1]).add(
          shiftOffsetRef.current
        );
        targetBox.set(min3, max3);
      }
    }
    if (targetBox.isEmpty()) return;
    const center = new THREE.Vector3();
    const size = new THREE.Vector3();
    targetBox.getCenter(center);
    targetBox.getSize(size);
    if (enterInterior) {
      // Place first-person wide-angle camera INSIDE the enclosed part/cabin without cutting any shell!
      cam.fov = 68;
      cam.near = 0.02;
      const alongX = size.x >= size.z;
      const bayLen = alongX && size.x > size.y * 4.5 ? Math.min(size.x / 6, 22.8) : alongX ? size.x : size.z;
      const step = Math.max(0.04, bayLen * 0.18);
      const eyeY = targetBox.min.y + size.y * 0.56;
      if (alongX) {
        const bayX = size.x > size.y * 4.5 ? center.x + size.x / 12 : center.x;
        cam.position.set(bayX - step * 0.45, eyeY, center.z);
        ctrl.target.set(bayX + step * 0.55, eyeY - size.y * 0.03, center.z);
      } else {
        cam.position.set(center.x, eyeY, center.z + step * 0.45);
        ctrl.target.set(center.x, eyeY - size.y * 0.03, center.z - step * 0.55);
      }
    } else {
      cam.fov = 34;
      cam.near = Math.max(0.002, Math.min(0.08, Math.max(size.y, size.z, 0.05) * 0.01));
      const span = Math.max(size.x, size.y, size.z, 0.02);
      const dist = Math.min(span, Math.max(size.y, size.z, 0.04) * 3.5) * 1.45;
      ctrl.target.copy(center);
      cam.position.set(center.x + dist * 0.65, center.y + dist * 0.42, center.z + dist * 0.85);
    }
    cam.updateProjectionMatrix();
    ctrl.update();
  };

  // Real-time 60 FPS GPU 3D Section Cutaway Clipping Plane (`剖切`)
  useEffect(() => {
    const renderer = rendererRef.current;
    const grp = sceneGroupRef.current;
    if (!renderer || !grp) return;
    if (!sectionOpen || canvasViewMode === "bed") {
      renderer.clippingPlanes = [];
      return;
    }
    const bbox = !subjectBoxRef.current.isEmpty()
      ? subjectBoxRef.current.clone()
      : new THREE.Box3().setFromObject(grp);
    if (bbox.isEmpty()) {
      renderer.clippingPlanes = [];
      return;
    }
    const t = Math.max(0.01, Math.min(0.99, sectionPct / 100));
    const sign = sectionFlip ? 1 : -1;
    let normal: THREE.Vector3;
    let cutCoord: number;
    if (sectionAxis === "y") {
      normal = new THREE.Vector3(0, sign, 0);
      cutCoord = bbox.min.y + (bbox.max.y - bbox.min.y) * t;
    } else if (sectionAxis === "x") {
      normal = new THREE.Vector3(sign, 0, 0);
      cutCoord = bbox.min.x + (bbox.max.x - bbox.min.x) * t;
    } else {
      normal = new THREE.Vector3(0, 0, sign);
      cutCoord = bbox.min.z + (bbox.max.z - bbox.min.z) * t;
    }
    // Plane equation: dot(normal, x) + constant >= 0 is KEPT by Three.js clippingPlanes
    const plane = new THREE.Plane(normal, -sign * cutCoord);
    renderer.clippingPlanes = [plane];
    grp.traverse((obj) => {
      const m = (obj as THREE.Mesh).material;
      if ((obj as THREE.Mesh).isMesh && m) {
        const mats = Array.isArray(m) ? m : [m];
        for (const mat of mats) {
          if (mat.side !== THREE.DoubleSide) {
            mat.side = THREE.DoubleSide;
            mat.needsUpdate = true;
          }
        }
      }
    });
  }, [sectionOpen, sectionAxis, sectionPct, sectionFlip, canvasViewMode, meshStats]);

  const snapView = (preset: "hero" | "iso" | "front" | "right" | "top") => {
    const cam = cameraRef.current;
    const ctrl = controlsRef.current;
    const grp = sceneGroupRef.current;
    if (!cam || !ctrl || !grp) return;
    if (preset === "hero" && heroViewRef.current) {
      cam.fov = heroViewRef.current.fov;
      ctrl.target.copy(heroViewRef.current.target);
      cam.position.copy(heroViewRef.current.pos);
      cam.updateProjectionMatrix();
      ctrl.update();
      return;
    }
    const bbox = !subjectBoxRef.current.isEmpty()
      ? subjectBoxRef.current.clone()
      : new THREE.Box3().setFromObject(grp);
    const center = new THREE.Vector3(0, 0.1, 0);
    const size = new THREE.Vector3(0.5, 0.5, 0.5);
    if (!bbox.isEmpty()) {
      bbox.getCenter(center);
      bbox.getSize(size);
    }
    const cross = Math.max(size.y, size.z, 0.1);
    const effX = size.x > cross * 4.5 ? Math.min(size.x, cross * 4.2) : size.x;
    if (size.x > cross * 4.5) {
      center.x = bbox.max.x - effX * 0.48;
    }
    const aspectComp = 1 / Math.min(1, Math.max(0.55, cam.aspect || 1));
    const d = Math.max(effX, size.y, size.z, 0.1) * 1.58 * aspectComp;
    ctrl.target.copy(center);
    if (preset === "front") cam.position.set(center.x, center.y + d * 0.12, center.z + d);
    else if (preset === "right") cam.position.set(center.x + d, center.y + d * 0.12, center.z);
    else if (preset === "top") cam.position.set(center.x, center.y + d * 1.25, center.z + 0.001);
    else cam.position.set(center.x + d * 0.72, center.y + d * 0.52, center.z + d * 0.82);
    cam.updateProjectionMatrix();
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
    if (aoEnabledRef.current && composerRef.current) {
      composerRef.current.render();
    } else {
      renderer.render(scene, camera);
    }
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

  // Apply real-time multi-stage Exploded View + BOM role/solo/visibility filtering at 60 FPS!
  useEffect(() => {
    const bindings = explodeBindingsRef.current;
    const linesGrp = explodeLinesGroupRef.current;
    if (linesGrp) linesGrp.clear();
    if (!bindings || bindings.length === 0) return;

    const smoothStep = (edge0: number, edge1: number, x: number) => {
      const t = Math.max(0, Math.min(1, (x - edge0) / Math.max(1e-4, edge1 - edge0)));
      return t * t * (3 - 2 * t);
    };

    const linePositions: number[] = [];

    for (const b of bindings) {
      const hiddenByUser = !!hiddenParts[b.partName];
      const hiddenBySolo = soloPartName !== null && b.partName !== soloPartName;
      const hiddenByRole = onlyPrintableFilter && b.role !== "printable";
      const isVis = !hiddenByUser && !hiddenBySolo && !hiddenByRole;
      b.node.visible = isVis;

      let stageT = 0;
      if (explodeFactor > 0.001) {
        if (b.stage === 3) stageT = smoothStep(0.0, 0.58, explodeFactor);
        else if (b.stage === 2) stageT = smoothStep(0.14, 0.82, explodeFactor);
        else if (b.stage === 1) stageT = smoothStep(0.26, 1.0, explodeFactor);
        else stageT = smoothStep(0.0, 1.0, explodeFactor) * 0.45;
      }

      b.node.position.copy(b.origLocalPos).addScaledVector(b.localDelta, stageT);

      if (isVis && showExplodeLines && stageT > 0.02 && b.stage > 0) {
        const endPt = b.worldAnchor.clone().addScaledVector(b.worldDelta, stageT);
        linePositions.push(
          b.worldAnchor.x,
          b.worldAnchor.y,
          b.worldAnchor.z,
          endPt.x,
          endPt.y,
          endPt.z
        );
      }
    }

    if (linesGrp && linePositions.length >= 6 && canvasViewMode !== "bed") {
      const lGeom = new THREE.BufferGeometry();
      lGeom.setAttribute("position", new THREE.Float32BufferAttribute(linePositions, 3));
      const lMat = new THREE.LineDashedMaterial({
        color: theme === "light" ? 0x059669 : 0x34d399,
        dashSize: 0.009,
        gapSize: 0.006,
        transparent: true,
        opacity: 0.65,
      });
      const lineSegs = new THREE.LineSegments(lGeom, lMat);
      lineSegs.computeLineDistances();
      linesGrp.add(lineSegs);
    }

    // Auto-focus camera when soloing an individual part
    if (soloPartName && cameraRef.current && controlsRef.current) {
      const targetBind = bindings.find((x) => x.partName === soloPartName);
      if (targetBind) {
        const sb = new THREE.Box3().setFromObject(targetBind.node);
        if (!sb.isEmpty()) {
          const sc = new THREE.Vector3();
          const ss = new THREE.Vector3();
          sb.getCenter(sc);
          sb.getSize(ss);
          const d = Math.max(ss.x, ss.y, ss.z, 0.03) * 2.1;
          controlsRef.current.target.copy(sc);
          cameraRef.current.position.set(sc.x + d * 0.72, sc.y + d * 0.55, sc.z + d * 0.82);
          controlsRef.current.update();
        }
      }
    }
  }, [
    explodeFactor,
    showExplodeLines,
    onlyPrintableFilter,
    soloPartName,
    hiddenParts,
    resolvedGlb,
    theme,
    canvasViewMode,
  ]);

  // Honor external request from `Print3dStudioPane` to open the 3D Bambu Lab P2S Build Plate view!
  useEffect(() => {
    if (forcedBedPlateIndex && forcedBedPlateIndex >= 1) {
      setActiveBedPlate(forcedBedPlateIndex);
      setCanvasViewMode("bed");
      onConsumeForcedBedPlate?.();
    }
  }, [forcedBedPlateIndex, onConsumeForcedBedPlate]);

  // Render authentic 3D Bambu Lab P2S (256×256×256 mm) Textured PEI Build Plate & Oriented Printable Parts!
  useEffect(() => {
    const modelGroup = sceneGroupRef.current;
    const bedGroup = bedGroupRef.current;
    const linesGrp = explodeLinesGroupRef.current;
    const grid = gridRef.current;
    if (!modelGroup || !bedGroup) return;

    if (canvasViewMode !== "bed" || !printLayout || printLayout.plates.length === 0) {
      bedGroup.visible = false;
      modelGroup.visible = true;
      if (linesGrp) linesGrp.visible = true;
      if (grid) grid.visible = true;
      return;
    }

    modelGroup.visible = false;
    if (linesGrp) linesGrp.visible = false;
    if (grid) grid.visible = false;
    bedGroup.visible = true;
    bedGroup.clear();

    const bx = (printLayout.bed_size_mm?.[0] || 256) / 1000;
    const by = (printLayout.bed_size_mm?.[1] || 256) / 1000;
    const bz = (printLayout.bed_size_mm?.[2] || 256) / 1000;

    // 1. Bambu Lab P2S Dark-Gold Textured PEI Spring-Steel Build Plate
    const peiMat = new THREE.MeshPhysicalMaterial({
      color: new THREE.Color("#2b2924"),
      metalness: 0.62,
      roughness: 0.56,
      bumpMap: getMatteMicroGrainMap(),
      bumpScale: 0.0005,
      clearcoat: 0.12,
    });
    const bedMesh = new THREE.Mesh(new THREE.BoxGeometry(bx, 0.0022, by), peiMat);
    bedMesh.position.set(0, -0.0011, 0);
    bedMesh.receiveShadow = true;
    bedGroup.add(bedMesh);

    // Front PEI grip/alignment tab characteristic of Bambu P1/P2/X1 plates
    const frontTab = new THREE.Mesh(new THREE.BoxGeometry(0.072, 0.0022, 0.014), peiMat);
    frontTab.position.set(0, -0.0011, by * 0.5 + 0.007);
    bedGroup.add(frontTab);

    // Crisp 16×16 mm calibration grid on PEI surface (16 divisions across 256 mm)
    const peiGrid = new THREE.GridHelper(bx, 16, 0xd97706, 0x4b473e);
    peiGrid.position.y = 0.00025;
    bedGroup.add(peiGrid);

    // 256×256×256 mm Z-Height Build Volume Envelope Wireframe
    const volBox = new THREE.Box3(
      new THREE.Vector3(-bx * 0.5, 0, -by * 0.5),
      new THREE.Vector3(bx * 0.5, bz, by * 0.5)
    );
    const volHelper = new THREE.Box3Helper(volBox, new THREE.Color(0x3b82f6));
    (volHelper.material as THREE.Material).transparent = true;
    (volHelper.material as THREE.Material).opacity = 0.28;
    bedGroup.add(volHelper);

    const plateObj =
      printLayout.plates.find((p) => p.plate_index === activeBedPlate) ||
      printLayout.plates[0];

    const stlLoader = new STLLoader();
    for (const pl of plateObj.placements) {
      const worldX = pl.center_xy_mm[0] / 1000 - bx * 0.5;
      const worldZ = pl.center_xy_mm[1] / 1000 - by * 0.5;
      const partMat = new THREE.MeshPhysicalMaterial({
        color: new THREE.Color(pl.color_hex || "#ea580c"),
        roughness: 0.36,
        metalness: 0.04,
        clearcoat: 0.16,
        bumpMap: getMatteMicroGrainMap(),
        bumpScale: 0.0002,
      });

      const resolvedStl = resolveArtifactUrl(pl.stl_url);
      if (resolvedStl) {
        stlLoader.load(resolvedStl, (geom) => {
          geom.computeVertexNormals();
          const mesh = new THREE.Mesh(geom, partMat);
          mesh.name = pl.part_name;
          // STL is in millimetres with Z-up and centered at (0,0,0..h); convert to Three.js metres Y-up!
          mesh.scale.set(0.001, 0.001, 0.001);
          mesh.rotation.x = -Math.PI / 2;
          mesh.position.set(worldX, 0.0003, worldZ);
          mesh.castShadow = true;
          mesh.receiveShadow = true;
          bedGroup.add(mesh);
        });
      } else {
        const sx = pl.size_mm[0] / 1000;
        const sy = pl.size_mm[1] / 1000;
        const sz = pl.size_mm[2] / 1000;
        const proxy = new THREE.Mesh(new THREE.BoxGeometry(sx, sz, sy), partMat);
        proxy.name = pl.part_name;
        proxy.position.set(worldX, sz * 0.5 + 0.0003, worldZ);
        proxy.castShadow = true;
        proxy.receiveShadow = true;
        bedGroup.add(proxy);
      }
    }

    if (cameraRef.current && controlsRef.current) {
      controlsRef.current.target.set(0, 0.035, 0);
      cameraRef.current.fov = 38;
      cameraRef.current.position.set(bx * 0.92, bx * 0.88, by * 1.12);
      cameraRef.current.updateProjectionMatrix();
      controlsRef.current.update();
    }
  }, [canvasViewMode, printLayout, activeBedPlate]);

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

  const primaryRaytraceMedia =
    resolvedPreview || resolvedContact || resolvedFilmstrip || null;

  return (
    <div style={{ position: "relative", width: "100%", height: "100%", overflow: "hidden" }}>
      {/* Main Surface: Interactive WebGL 3D, 50/50 Side-by-Side Split Compare, or Full-Canvas Bob Path-Traced Render */}
      <div
        style={{
          display: "flex",
          width: "100%",
          height: "100%",
        }}
      >
        <div
          ref={mountRef}
          style={{
            width:
              canvasViewMode === "split" && hasAnyPipMedia
                ? "50%"
                : canvasViewMode === "raytrace" && hasAnyPipMedia
                ? "0%"
                : "100%",
            height: "100%",
            overflow: "hidden",
            transition: "width 0.16s ease",
          }}
        />

        {(canvasViewMode === "split" || canvasViewMode === "raytrace") && hasAnyPipMedia && (
          <div
            style={{
              width: canvasViewMode === "split" ? "50%" : "100%",
              height: "100%",
              borderLeft:
                canvasViewMode === "split" ? "1px solid var(--border-strong)" : "none",
              background: theme === "light" ? "#e8e5de" : "#0c0d11",
              display: "flex",
              flexDirection: "column",
              alignItems: "center",
              justifyContent: "center",
              padding: "46px 14px 62px",
              position: "relative",
            }}
          >
            {resolvedMp4 && pipMode === "video" ? (
              <video
                key={resolvedMp4}
                src={resolvedMp4}
                controls
                autoPlay
                loop
                muted
                crossOrigin="anonymous"
                style={{
                  maxWidth: "100%",
                  maxHeight: "100%",
                  borderRadius: 12,
                  boxShadow: "var(--shadow-popover)",
                  background: "#000",
                }}
              />
            ) : (
              <img
                src={
                  (pipMode === "contact" && resolvedContact) ||
                  (pipMode === "filmstrip" && resolvedFilmstrip) ||
                  primaryRaytraceMedia ||
                  ""
                }
                alt="Bob Path-Traced Ground Truth"
                style={{
                  maxWidth: "100%",
                  maxHeight: "100%",
                  objectFit: "contain",
                  borderRadius: 12,
                  boxShadow: "var(--shadow-popover)",
                }}
              />
            )}
            <div
              style={{
                marginTop: 8,
                display: "flex",
                alignItems: "center",
                gap: 5,
                fontSize: 11,
                color: "var(--text-secondary)",
              }}
            >
              <span>Bob 蒙特卡洛全局光照光追输出</span>
              {resolvedPreview && (
                <button
                  className={`icon-btn ${pipMode === "preview" || pipMode === "off" ? "active" : ""}`}
                  style={{ height: 21, fontSize: 10.5, padding: "0 7px" }}
                  onClick={() => setPipMode("preview")}
                >
                  主视图
                </button>
              )}
              {resolvedContact && (
                <button
                  className={`icon-btn ${pipMode === "contact" ? "active" : ""}`}
                  style={{ height: 21, fontSize: 10.5, padding: "0 7px" }}
                  onClick={() => setPipMode("contact")}
                >
                  四视图
                </button>
              )}
              {resolvedFilmstrip && (
                <button
                  className={`icon-btn ${pipMode === "filmstrip" ? "active" : ""}`}
                  style={{ height: 21, fontSize: 10.5, padding: "0 7px" }}
                  onClick={() => setPipMode("filmstrip")}
                >
                  分镜
                </button>
              )}
              {resolvedMp4 && (
                <button
                  className={`icon-btn ${pipMode === "video" ? "active" : ""}`}
                  style={{ height: 21, fontSize: 10.5, padding: "0 7px" }}
                  onClick={() => setPipMode("video")}
                >
                  MP4
                </button>
              )}
            </div>
          </div>
        )}
      </div>

      {/* Top Responsive Flex HUD: Watertight Mesh Summary + View Mode Switcher + Camera/AO/Lighting Pills */}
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
        <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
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

          {(hasAnyPipMedia || (printLayout && printLayout.plates.length > 0)) && (
            <div
              style={{
                display: "flex",
                alignItems: "center",
                gap: 2,
                padding: 2,
                borderRadius: 999,
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-subtle)",
                boxShadow: "0 2px 10px rgba(0,0,0,0.08)",
                pointerEvents: "auto",
              }}
            >
              <button
                className={`icon-btn ${canvasViewMode === "3d" ? "active" : ""}`}
                style={{ height: 22, fontSize: 11, padding: "0 8px", borderRadius: 999 }}
                title="全画布实时交互 3D (支持鼠标旋转缩放、爆炸图、@部件点选)"
                onClick={() => setCanvasViewMode("3d")}
              >
                实时 3D
              </button>
              {hasAnyPipMedia && (
                <>
                  <button
                    className={`icon-btn ${canvasViewMode === "split" ? "active" : ""}`}
                    style={{ height: 22, fontSize: 11, padding: "0 8px", borderRadius: 999 }}
                    title="左屏实时交互 3D + 右屏 Bob 物理光追渲染同屏对比"
                    onClick={() => setCanvasViewMode("split")}
                  >
                    <Columns2 size={11.5} />
                    <span>双屏对比</span>
                  </button>
                  <button
                    className={`icon-btn ${canvasViewMode === "raytrace" ? "active" : ""}`}
                    style={{ height: 22, fontSize: 11, padding: "0 8px", borderRadius: 999 }}
                    title="全屏查看 Bob 蒙特卡洛路径追踪高清渲染图"
                    onClick={() => setCanvasViewMode("raytrace")}
                  >
                    <ImageIcon size={11.5} />
                    <span>光追大图</span>
                  </button>
                </>
              )}
              {printLayout && printLayout.plates.length > 0 && (
                <button
                  className={`icon-btn ${canvasViewMode === "bed" ? "active" : ""}`}
                  style={{ height: 22, fontSize: 11, padding: "0 8px", borderRadius: 999 }}
                  title="查看拓竹 P2S (256×256×256 mm) 纹理 PEI 热床三维摆盘预览"
                  onClick={() => setCanvasViewMode("bed")}
                >
                  <Printer size={11.5} />
                  <span>P2S 摆盘 ({printLayout.plates.length}盘)</span>
                </button>
              )}
            </div>
          )}

          {/* Decoupled Canvas Deliverable Target Switcher (Main Assembly vs Decomposed Individual Parts) */}
          {onSelectTargetPath &&
            assemblyManifest?.deliverables &&
            assemblyManifest.deliverables.some((d) => d.kind === "part_pipe") && (
              <select
                className="form-select mono"
                style={{
                  height: 26,
                  fontSize: 11,
                  padding: "0 8px",
                  borderRadius: 999,
                  maxWidth: 190,
                  pointerEvents: "auto",
                  background: "var(--bg-elevated)",
                }}
                value={activeTargetPath}
                title="解耦切换当前 3D 画布编译渲染目标（主装配体 vs 独立零件 .pipe）"
                onChange={(e) => {
                  setSoloPartName(null);
                  setCanvasViewMode("3d");
                  onSelectTargetPath(e.target.value);
                }}
              >
                <option value="scene.pipe">总装场景 (scene.pipe)</option>
                {assemblyManifest.deliverables
                  .filter((d) => d.kind === "part_pipe")
                  .map((d) => (
                    <option key={d.path} value={d.path}>
                      单件: {d.label}
                    </option>
                  ))}
              </select>
            )}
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
        {hasHeroCamera && (
          <button
            className="icon-btn"
            style={{ height: 24, fontSize: 11, padding: "0 7px" }}
            title="对齐至 Bob 脚本设定的主构图镜头 (camera)"
            onClick={() => snapView("hero")}
          >
            HERO
          </button>
        )}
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
          className={`icon-btn ${explodeOpen || explodeFactor > 0.01 ? "active" : ""}`}
          style={{ height: 24, fontSize: 11, padding: "0 7px" }}
          title="开启实时三级装配爆炸分解图 (Exploded View)"
          onClick={() => {
            if (!explodeOpen) {
              setExplodeOpen(true);
              setCanvasViewMode("3d");
              if (explodeFactor < 0.05) setExplodeFactor(0.65);
            } else {
              setExplodeOpen(false);
              setExplodeFactor(0);
            }
          }}
        >
          <Expand size={12} />
          <span>爆炸图</span>
        </button>
        <button
          className={`icon-btn ${sectionOpen ? "active" : ""}`}
          style={{ height: 24, fontSize: 11, padding: "0 7px" }}
          title="开启 60FPS 实时三维剖切平面 (查看列车客室、建筑室内、外壳壁厚与内部齿轮配合)"
          onClick={() => {
            setSectionOpen((v) => !v);
            setCanvasViewMode("3d");
          }}
        >
          <Scissors size={12} />
          <span>剖切</span>
        </button>
        <button
          className={`icon-btn ${showBomPopover || soloPartName || onlyPrintableFilter ? "active" : ""}`}
          style={{ height: 24, fontSize: 11, padding: "0 7px" }}
          title="装配零件树 · 单零件独显 (Solo) · 仅看 3D 打印结构件"
          onClick={() => setShowBomPopover((v) => !v)}
        >
          <Layers size={12} />
          <span>零件树</span>
        </button>
        <button
          className={`icon-btn ${aoEnabled ? "active" : ""}`}
          style={{ height: 24, fontSize: 11, padding: "0 7px" }}
          title="切换屏幕空间环境光遮蔽 (GTAO 接缝接触阴影与 4x MSAA 质感增强)"
          onClick={() => setAoEnabled((v) => !v)}
        >
          <Sparkles size={12} />
          <span>AO</span>
        </button>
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
          onClick={() => snapView(hasHeroCamera ? "hero" : "iso")}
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

      {/* Bambu Lab P2S Multi-Plate Switcher Bar when in `bed` Build-Plate View */}
      {canvasViewMode === "bed" && printLayout && printLayout.plates.length > 0 && (
        <div
          style={{
            position: "absolute",
            top: 48,
            left: "50%",
            transform: "translateX(-50%)",
            padding: "5px 10px",
            borderRadius: 999,
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-strong)",
            boxShadow: "var(--shadow-popover)",
            display: "flex",
            alignItems: "center",
            gap: 6,
            fontSize: 11.5,
            zIndex: 6,
          }}
        >
          <Printer size={13} style={{ color: "var(--accent-emerald)" }} />
          <strong>拓竹 {printLayout.printer_model} 热床 (256³mm):</strong>
          {printLayout.plates.map((pl) => (
            <button
              key={pl.plate_index}
              className={`icon-btn ${activeBedPlate === pl.plate_index ? "active" : ""}`}
              style={{ height: 22, fontSize: 11, padding: "0 8px", borderRadius: 999 }}
              onClick={() => setActiveBedPlate(pl.plate_index)}
            >
              <span
                style={{
                  width: 8,
                  height: 8,
                  borderRadius: "50%",
                  background: pl.color_hex,
                  display: "inline-block",
                }}
              />
              <span>
                第 {pl.plate_index} 盘 ({pl.part_count}件 · {pl.estimated_filament_grams}g)
              </span>
            </button>
          ))}
        </div>
      )}

      {/* Floating Assembly BOM Part Tree & Single-Part Solo / Printable Filter Popover */}
      {showBomPopover && (
        <div
          style={{
            position: "absolute",
            top: 46,
            right: 12,
            width: 290,
            maxHeight: "calc(100% - 120px)",
            borderRadius: 12,
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-strong)",
            boxShadow: "var(--shadow-popover)",
            display: "flex",
            flexDirection: "column",
            overflow: "hidden",
            zIndex: 8,
          }}
        >
          <div
            style={{
              padding: "8px 11px",
              borderBottom: "1px solid var(--border-subtle)",
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              fontSize: 12,
              fontWeight: 600,
            }}
          >
            <span>装配体零件树 ({parts.length})</span>
            <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
              {(soloPartName || onlyPrintableFilter || Object.keys(hiddenParts).length > 0) && (
                <button
                  className="ghost-pill"
                  style={{ height: 21, fontSize: 10.5, padding: "0 6px" }}
                  onClick={() => {
                    setSoloPartName(null);
                    setOnlyPrintableFilter(false);
                    setHiddenParts({});
                  }}
                >
                  全部显示
                </button>
              )}
              <button
                className="icon-btn"
                style={{ height: 20, minWidth: 20, padding: 0 }}
                onClick={() => setShowBomPopover(false)}
              >
                <X size={12} />
              </button>
            </div>
          </div>

          <div
            style={{
              padding: "6px 11px",
              borderBottom: "1px solid var(--border-subtle)",
              fontSize: 11.5,
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
            }}
          >
            <label style={{ display: "flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
              <input
                type="checkbox"
                checked={onlyPrintableFilter}
                onChange={(e) => {
                  setSoloPartName(null);
                  setOnlyPrintableFilter(e.target.checked);
                }}
              />
              <span>仅显示 3D 打印结构件 (隐藏台面/电机)</span>
            </label>
          </div>

          <div style={{ overflowY: "auto", padding: 6, display: "flex", flexDirection: "column", gap: 2 }}>
            {(assemblyManifest?.parts || parts.map((p) => ({
              name: p.name,
              role: "printable" as const,
              color_hex: "#94a3b8",
              subsystem: p.material,
            }))).map((mp) => {
              const isSolo = soloPartName === mp.name;
              const isHidden = !!hiddenParts[mp.name];
              return (
                <div
                  key={mp.name}
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    padding: "4px 7px",
                    borderRadius: 7,
                    background: isSolo ? "var(--bg-hover)" : "transparent",
                    fontSize: 11.5,
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      gap: 6,
                      minWidth: 0,
                      flex: 1,
                      cursor: "pointer",
                      opacity: isHidden ? 0.42 : 1,
                    }}
                    onClick={() => onSelectPart(mp.name)}
                  >
                    <span
                      style={{
                        width: 8,
                        height: 8,
                        borderRadius: 2,
                        background: mp.color_hex,
                        flexShrink: 0,
                      }}
                    />
                    <span
                      className="mono"
                      style={{
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      }}
                    >
                      {mp.name}
                    </span>
                  </div>
                  <div style={{ display: "flex", alignItems: "center", gap: 3 }}>
                    <button
                      className="icon-btn"
                      style={{ height: 20, fontSize: 10, padding: "0 5px" }}
                      title="镜头聚焦至此零件微距特写"
                      onClick={() => focusCameraOnPart(mp.name, false)}
                    >
                      聚焦
                    </button>
                    <button
                      className="icon-btn"
                      style={{ height: 20, fontSize: 10, padding: "0 5px" }}
                      title="第一人称内窥进入此腔体/车厢内部"
                      onClick={() => focusCameraOnPart(mp.name, true)}
                    >
                      内窥
                    </button>
                    <button
                      className={`icon-btn ${isSolo ? "active" : ""}`}
                      style={{ height: 20, fontSize: 10, padding: "0 5px" }}
                      title="独显此零件并聚焦镜头"
                      onClick={() => {
                        const next = isSolo ? null : mp.name;
                        setSoloPartName(next);
                        if (next) focusCameraOnPart(next, false);
                      }}
                    >
                      {isSolo ? "退出" : "独显"}
                    </button>
                    <button
                      className="icon-btn"
                      style={{ height: 20, minWidth: 20, padding: 0 }}
                      title={isHidden ? "显示此零件" : "隐藏此零件"}
                      onClick={() =>
                        setHiddenParts((prev) => ({ ...prev, [mp.name]: !prev[mp.name] }))
                      }
                    >
                      {isHidden ? <EyeOff size={11} /> : <Eye size={11} />}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Real-Time 60 FPS GPU 3D Section Cutaway Plane Bar */}
      {sectionOpen && canvasViewMode !== "bed" && (
        <div
          style={{
            position: "absolute",
            bottom: explodeOpen || explodeFactor > 0.005 ? 102 : 58,
            left: 14,
            right: pipMode !== "off" && hasAnyPipMedia && canvasViewMode === "3d" ? 210 : 14,
            padding: "7px 12px",
            borderRadius: 11,
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-strong)",
            boxShadow: "var(--shadow-composer)",
            display: "flex",
            alignItems: "center",
            gap: 8,
            fontSize: 11.5,
            zIndex: 5,
          }}
        >
          <Scissors size={13} style={{ color: "var(--accent-amber)", flexShrink: 0 }} />
          <span style={{ fontWeight: 600, whiteSpace: "nowrap" }}>实时剖切 {sectionPct}%</span>
          <div style={{ display: "flex", gap: 3, flexShrink: 0 }}>
            {([
              { id: "z" as const, label: "侧壁纵剖" },
              { id: "y" as const, label: "掀顶俯剖" },
              { id: "x" as const, label: "横断面" },
            ]).map((ax) => (
              <button
                key={ax.id}
                className={`icon-btn ${sectionAxis === ax.id ? "active" : ""}`}
                style={{ height: 21, fontSize: 10.5, padding: "0 6px", whiteSpace: "nowrap" }}
                onClick={() => setSectionAxis(ax.id)}
              >
                {ax.label}
              </button>
            ))}
          </div>
          <input
            type="range"
            min={2}
            max={98}
            value={sectionPct}
            onChange={(e) => setSectionPct(Number(e.target.value))}
            style={{ flex: 1, minWidth: 60, accentColor: "var(--accent-amber)", cursor: "pointer" }}
          />
          <button
            className={`ghost-pill ${sectionFlip ? "active" : ""}`}
            style={{ height: 21, fontSize: 10.5, padding: "0 7px", whiteSpace: "nowrap", flexShrink: 0 }}
            onClick={() => setSectionFlip((v) => !v)}
          >
            反向
          </button>
          <button
            className="icon-btn"
            style={{ height: 20, minWidth: 20, padding: 0 }}
            onClick={() => setSectionOpen(false)}
          >
            <X size={11.5} />
          </button>
        </div>
      )}

      {/* Real-Time Interactive Multi-Stage Exploded View Slider Bar */}
      {(explodeOpen || explodeFactor > 0.005) && canvasViewMode !== "bed" && (
        <div
          style={{
            position: "absolute",
            bottom: 58,
            left: 14,
            right: pipMode !== "off" && hasAnyPipMedia && canvasViewMode === "3d" ? 210 : 14,
            padding: "7px 12px",
            borderRadius: 11,
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-strong)",
            boxShadow: "var(--shadow-composer)",
            display: "flex",
            alignItems: "center",
            gap: 10,
            fontSize: 11.5,
            zIndex: 5,
          }}
        >
          <Expand size={13} style={{ color: "var(--accent-emerald)", flexShrink: 0 }} />
          <span style={{ fontWeight: 600, whiteSpace: "nowrap" }}>
            爆炸分解 {Math.round(explodeFactor * 100)}%
          </span>
          <input
            type="range"
            min={0}
            max={100}
            value={Math.round(explodeFactor * 100)}
            onChange={(e) => setExplodeFactor(Number(e.target.value) / 100)}
            style={{ flex: 1, accentColor: "var(--accent-emerald)", cursor: "pointer" }}
          />
          <label
            style={{
              display: "flex",
              alignItems: "center",
              gap: 4,
              whiteSpace: "nowrap",
              cursor: "pointer",
            }}
          >
            <input
              type="checkbox"
              checked={showExplodeLines}
              onChange={(e) => setShowExplodeLines(e.target.checked)}
            />
            <span>装配引线</span>
          </label>
          <button
            className="ghost-pill"
            style={{ height: 22, fontSize: 10.5, padding: "0 7px" }}
            onClick={() => setExplodeFactor(0)}
          >
            归位
          </button>
          <button
            className="icon-btn"
            style={{ height: 20, minWidth: 20, padding: 0 }}
            onClick={() => {
              setExplodeFactor(0);
              setExplodeOpen(false);
            }}
          >
            <X size={11.5} />
          </button>
        </div>
      )}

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
      {canvasViewMode === "3d" && pipMode !== "off" && hasAnyPipMedia && (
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
