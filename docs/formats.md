# Supported formats

What Model Viewer reads from each file type. Back to the [README](../README.md).

## glTF 2.0 (`.glb`, `.gltf`)

| Extension | Support |
|---|---|
| `KHR_draco_mesh_compression` | yes |
| `EXT_meshopt_compression`, `KHR_meshopt_compression` | yes, all filters |
| `KHR_mesh_quantization` | yes |
| `EXT_mesh_gpu_instancing` | yes |
| `KHR_texture_basisu` | yes: KTX2 with ETC1S or UASTC, zstd; not HDR |
| `EXT_texture_webp` | yes |
| `EXT_texture_avif` | no: the plain image is used if the file has one, else the texture is left out |
| `KHR_texture_transform` | yes |
| `KHR_materials_unlit`, `_emissive_strength`, `_ior` | yes |
| `KHR_materials_specular` | factors (textures ignored) |
| `KHR_materials_pbrSpecularGlossiness` | converted to metallic-roughness |
| `KHR_materials_transmission` | drawn as transparency |
| `KHR_materials_volume`, `_clearcoat`, `_sheen`, `_iridescence`, `_anisotropy`, `_dispersion`, `_diffuse_transmission`, `_variants` | loaded, no visible effect |
| `KHR_lights_punctual` | lights the model when *Lights from the file* is on (View panel); no shadows |

An unknown required extension is reported as a warning and the model still
loads. The Details panel colours each extension a file uses by how well it
is supported.

## FBX and USD

Both are converted on load to what glTF would describe (Y up, metres,
metallic-roughness materials), so the viewer, thumbnails and every view
work the same. The Details panel's generator line names the source, for
example `Maya 2014 (FBX 7.4 binary)` or `USD (Z up, 0.01 m per unit)`.

| | FBX (`.fbx`) | USD (`.usd`, `.usda`, `.usdc`, `.usdz`) |
|---|---|---|
| Files | binary and ASCII | references, payloads, variants, instancing |
| Geometry | polygons, normals, two UV sets, vertex colours; NURBS and lines not shown | `Mesh`, normals (smoothed for subdivision surfaces without them), UVs, `displayColor`; built-in shapes (Cube, Sphere, …) not shown |
| Materials | Lambert, Phong and PBR; base colour, normal, occlusion and emissive textures; metalness and roughness as factors | `UsdPreviewSurface`: base colour, emissive, normal and occlusion textures; metallic, roughness, opacity and IOR as factors; per-face materials |
| Textures | embedded, or next to the file (also in `textures/`); PNG, JPEG, TGA, BMP, WebP | inside the `.usdz`, or resolved as USD does |
| Animation | node animation; skinning; blend shapes, without their animated weights | skinning (`UsdSkel`, four joints per point) with `SkelAnimation`; animated transforms; one clip over the stage's time codes; not yet: blend shapes, animated points |

## MagicaVoxel (`.vox`)

Voxel models from MagicaVoxel and the many tools that write its format
are turned into meshes on load (`crates/mv-core/src/vox.rs`):

| | |
|---|---|
| Geometry | each model's visible voxel faces (faces between two voxels are left out), merged into rectangles of one colour; flat normals; the palette colour per vertex |
| Scene | the scene graph's transforms (translation and quarter-turn rotations), groups and shapes, with a model placed several times drawn from one mesh; hidden objects and hidden layers are left out; files without a scene graph show their first model |
| Materials | diffuse voxels are matte; metal (metalness, roughness), glass (transparency, drawn blended) and emissive voxels get their own material per colour; MagicaVoxel's render settings (lights, sky, camera) are not used |
| Units | Z up turned to Y up; one voxel is one metre, as in MagicaVoxel's own OBJ export |
| Not yet | animation frames (the first frame is shown) |

## Gaussian splats (`.ply`, `.splat`, `.spz`)

A Gaussian splatting capture is millions of soft, coloured ellipsoids
("splats") instead of triangles. They load into the scene's splats
(`crates/mv-core/src/splat.rs`, `ply.rs`, `spz.rs`) and are drawn sorted
back to front and blended, over and behind any meshes, in the window,
the browser and the thumbnails.

| | |
|---|---|
| Files | the PLY files Gaussian splatting training writes (binary or ASCII), SuperSplat's compressed `.ply`, antimatter15's `.splat`, Niantic's `.spz` (versions 2 to 4) |
| Colour | the base colour, opacity and view-dependent colour (spherical harmonics up to degree 3, stored in 8 bits; degree 4 keeps its first three degrees); `.splat` has no view-dependent colour |
| Units | turned from Gaussian splatting's Y down to Y up; also `.spz`, whose specification says Y up but whose files (World Labs' Marble exports, Spark's samples) are Y down |
| Framing | the view frames most of the splats, leaving out the 2% farthest along each axis: captures often have stray splats far out |
| Shading | splats are drawn as captured: lighting, shadows, the shading modes and the materials and textures lists do not apply; Exposure does |
| Limits | the GPU must hold the splats in one buffer (about 3 million in a browser, more on the desktop); beyond that the rest are left out, with a note in the Checks card. In the browser, splats are re-sorted on every frame the view moves, so captures of millions of splats turn less smoothly there |
| Not yet | glTF's `KHR_gaussian_splatting`, PlayCanvas `.sog` |

## PLY (`.ply`)

A `.ply` that is not a splat capture is a mesh or a point cloud:

| | |
|---|---|
| Meshes | faces of any number of corners (as triangle fans), normals (else smoothed), vertex colours and alpha, UVs; drawn two-sided; texture images named in comments are not loaded |
| Point clouds | vertices without faces are drawn as round splats about as wide as the gaps between the points, in their colour (else grey) |

## Models on the web

**File → Open URL** (or a link on the command line) downloads the model
into a temporary folder, opens it, and deletes the download.

- The link must point at the file itself; a web page about a model is
  reported as such. GitHub file pages (`github.com/…/blob/…`) are turned
  into links to the raw file.
- A `.gltf` also brings the buffers and textures it refers to, from next
  to it on the same server. So do FBX and USD files: the texture files
  they refer to are fetched from beside them (by their relative path, or
  by file name when the path leads elsewhere) and the model is loaded
  again. Textures the server does not have are left out. USD sublayers
  and references to other `.usd` files are not fetched.
- Links that need a sign-in are not supported. Files up to 1 GB, 2 GB with
  a `.gltf`'s other files.

## Rendering

- Metallic-roughness PBR: base colour, metallic-roughness, normal, occlusion
  and emissive textures, vertex colours, alpha mask and blend, double-sided
  materials; 4× MSAA and anisotropic texture filtering.
- One key light, fixed in the world, with shadows on the model and the
  ground, plus soft ambient light.
- Direct3D 12 or Vulkan on Windows, Metal on macOS.

## Animation

- Node animation (translation, rotation, scale) and morph targets, with
  linear, step and cubic-spline keys; skinning with four joints per vertex.
- The first animation plays when a model opens.
- A file with animations but no meshes (a clip meant for another model)
  opens as its skeleton, playing the animation.
- Thumbnails show models in their rest pose, and animation-only files as
  their skeleton.
