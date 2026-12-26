# Estado Actual del Proyecto - Voxel Game

**Fecha de última actualización**: Diciembre 2026
**Rama activa**: `opt/raymarch-far-terrain` (se fusiona a `main` en #24)

## Resumen

Juego voxel en primera persona construido con Bevy 0.17 + Rapier3D. Mapa
finito de 3 km × 9 km centrado en el origen, generado desde una semilla, dividido en
chunks de 32³ voxels de 0.1 m. El terreno se dibuja en tres capas: chunks Real
cerca, chunks LOD (solo superficie) a media distancia y terreno lejano trazado
por rayos (raymarching) hasta varios kilómetros.

**Rendimiento medido** (benchmark automático, Apple M3 Max, 2560×1440):
~21–23 ms por frame caminando (~45 FPS). El sombreado del terreno lejano cuesta
unos 3–6 ms por frame. Detalle en `docs/benchmark.md`.

## Hacia dónde va

El plan vive en GitHub (tablero **bevy_game**, proyecto #14):

- **#23** Mapa online de 3×9 km con tres zonas de bioma; voxel de terreno 0.1 m.
- **#29** Árboles grandes y naturales a toda distancia: voxeles talables cerca,
  copias trazadas por rayos lejos.
- **#36** Proyectiles de largo alcance que cruzan el mapa.
- **#12** Enemigos y dificultad por progreso.

---

## ✅ Sistemas Implementados

### Generación de terreno
- **Tipos de mundo** (`WorldKind`, elegido en el menú): Normal, Desert, Ice,
  Mangrove, Test y Benchmark. Test y Benchmark usan semilla fija (1337).
- **Altura por columna** con FastNoiseLite (`BiomeGenerator::generate_height`),
  capas por profundidad (pasto/tierra/piedra) y agua bajo el nivel del mar en el
  manglar.
- **Archivos**: `src/voxel/biomes.rs`, `src/voxel/dynamic_chunks.rs`

### Chunks Real (cerca, con física)
- Hasta `REAL_RADIUS` = 32 chunks (~102 m); se descargan pasado `REAL_KEEP` = 36.
- Generación y mallado asíncronos (`AsyncComputeTaskPool`), hasta 64 chunks en vuelo.
- Colisión solo a `PHYSICS_CHUNK_RADIUS` = 2 chunks del jugador.
- Chunks enteramente de aire se marcan como vacíos y no se mallan.
- **Archivo**: `src/voxel/chunk_loading.rs`

### Chunks LOD (media distancia)
- Mallas de superficie sin colisión hasta `CHUNK_LOAD_RADIUS` = 64 chunks (~205 m).
- Transición Real ↔ LOD por columna, sin huecos (se carga antes de descargar).
- **Archivos**: `src/voxel/lod_chunks.rs`, `docs/chunk_lod_system.md`

### Terreno lejano (raymarching)
- Anillos de teselas de 64×64 columnas alrededor del jugador; celdas de 0.4 m
  cerca que se duplican por nivel (8 niveles, hasta ~33 km).
- El shader recorre una pirámide de alturas máximas para saltar espacio vacío.
- Cada columna de chunk tiene un solo dueño (cerca o lejos) mediante una máscara
  de cobertura, sin solapes ni huecos.
- **Archivos**: `src/voxel/far_terrain.rs`, `src/voxel/far_terrain/near_coverage.rs`,
  `src/voxel/raymarch.rs` (referencia en CPU con tests), `assets/shaders/far_terrain.wgsl`,
  `docs/raymarch_far_terrain_plan.md`

### Greedy meshing binario
- Fusiona caras del mismo material con operaciones de bits y usa los bordes de
  los chunks vecinos para no dibujar caras ocultas.
- **Archivo**: `src/voxel/greedy_meshing.rs`

### Color y materiales
- Un solo `ChunkMaterial` compartido: `StandardMaterial` + extensión de paleta
  que varía el tono por voxel en el fragment shader.
- **Archivos**: `src/voxel/palette_material.rs`, `assets/shaders/voxel_palette.wgsl`

### Vegetación
- Biomas según su equivalente real: Normal es bosque templado (robles, abedules,
  arces, algún árbol viejo o sauce) y Helado es montaña con pinos nevados.
- Árboles voxel estampados en los chunks de forma determinista (varias especies,
  roble realista incluido), separados por bloques según el bioma. El
  roble, el abedul, el arce, el árbol viejo y los árboles muertos salen de un generador común
  (`trees/organic.rs`, un `Spec` por especie); el sauce llorón
  (`trees/willow.rs`) es un árbol singular, uno cada ~60 m como mucho.
- Relleno del suelo en grupos: rocas, troncos caídos, tocones, helechos, cactus
  barril, agujas de roca y de hielo, árboles muertos (`trees/props.rs`); pasto
  corto, manchas de pasto alto y de flores (`grass.rs`).
- Entre ~102 y 205 m, los árboles se dibujan como formas analíticas trazadas por
  rayos (`raycast_trees.rs`). **Más allá de 205 m no hay árboles** (#29).
- **Archivos**: `src/vegetation/`, `src/voxel/raycast_trees.rs`

### Cielo
- Atmósfera física, ciclo día/noche, nubes, niebla por distancia.
- **Archivos**: `src/sky/`

### Destrucción y física
- Raycast desde la cámara, romper voxels según la herramienta; los cambios se
  guardan como diffs sobre la semilla (`VoxelDiffs`).
- Rapier3D: colisores desde la malla de cada chunk Real cercano.
- **Archivos**: `src/voxel/destruction.rs`, `src/physics/`

### UI y estados
- `MainMenu` → `InGame` → `Paused`; menú de selección de mundo, HUD con
  inventario, menú de pausa.
- **Archivos**: `src/ui/`, `src/core/states.rs`

### Herramientas de rendimiento
- Benchmark automático con ruta fija: `python3 scripts/run_benchmark.py`;
  con `--offscreen`, sin el límite de la pantalla
- Comparar dos versiones: `python3 scripts/compare_versions.py main`
  (`docs/benchmark.md`).
- Perfilado con Tracy (`--features tracy`) y aislamiento de fragment shaders
  (`docs/profiling.md`, `docs/gpu_profiling.md`).

---

## ⚠️ Problemas Conocidos

| Problema | Impacto |
|----------|---------|
| Sin árboles más allá de ~205 m | El bosque desaparece a media distancia (#29) |
| Frustum culling solo cubre `BaseChunk`, no `LodChunk` | Se dibujan LODs detrás de la cámara |
| El terreno lejano escribe su propia profundidad | La GPU no puede descartar píxeles ocultos antes de sombrear |
| El terreno lejano dibuja anillos de hasta ~33 km (recortados al mapa) | Más alcance del necesario para 3–4 km de vista (#28) |

---

## 📊 Constantes de Configuración

```rust
// src/core/constants.rs
BASE_CHUNK_SIZE = 32        // voxels por lado de chunk
VOXEL_SIZE = 0.1            // metros por voxel → chunk de 3.2 m
MAP_HALF_EXTENT_M = (1500, 4500)  // mapa de 3 km (X) × 9 km (Z), centrado

// src/voxel/chunk_loading.rs
REAL_RADIUS = 32            // chunks Real hasta aquí
REAL_KEEP = 36              // histéresis de descarga Real → LOD
CHUNK_LOAD_RADIUS = 64      // borde de los LOD
CHUNK_UNLOAD_RADIUS = 70
MAX_CHUNKS_IN_FLIGHT = 64   // chunks Real generándose o mallándose
PHYSICS_CHUNK_RADIUS = 2    // colisores solo cerca del jugador

// src/voxel/far_terrain.rs
LEVEL0_CELL_M = 0.4         // celda más fina del terreno lejano
LEVELS = 8                  // niveles de anillo
RING_RADIUS = 10            // teselas por lado de cada anillo
```

---

## 🎮 Controles

| Tecla | Acción |
|-------|--------|
| WASD | Movimiento |
| Espacio | Saltar / nadar hacia arriba |
| Shift izquierdo | Nadar hacia abajo |
| Mouse | Mirar alrededor |
| Click izquierdo (mantener) | Romper voxel |
| 1–4 | Cambiar herramienta |
| Tab (mantener) | Inventario |
| ESC | Pausa |
| F3 / F4 / F5 | Debug: sombras / teselas LOD / atmósfera, bloom y nubes |
| F6 | Debug: teñir el terreno lejano por nivel |
| F8 | Grabar perfil (con `--features tracy`) |

---

## 📁 Archivos Clave

```
src/
├── main.rs                  # Inicialización, registro de sistemas
├── core/                    # Constantes, estados, recursos (semilla, tipo de mundo)
├── voxel/
│   ├── biomes.rs            # BiomeGenerator, TerrainGenerator
│   ├── dynamic_chunks.rs    # BaseChunk, generate_terrain()
│   ├── chunk_loading.rs     # Carga/descarga async, transición Real ↔ LOD
│   ├── greedy_meshing.rs    # Mallado binario con bordes de vecinos
│   ├── lod_chunks.rs        # LodChunk y su malla
│   ├── far_terrain.rs       # Terreno lejano por raymarching
│   ├── far_terrain/near_coverage.rs  # Dueño de cada columna (cerca/lejos)
│   ├── raymarch.rs          # Referencia en CPU del trazado + tests
│   ├── raycast_trees.rs     # Árboles analíticos a media distancia
│   ├── destruction.rs       # Raycast + romper voxels
│   ├── frustum_culling.rs   # Culling por distancia y ángulo
│   └── voxel_types.rs       # VoxelType
├── vegetation/              # Árboles y pasto
├── sky/                     # Atmósfera, día/noche, nubes
├── player/                  # Controlador, cámara, nado
├── physics/                 # Integración Rapier3D
├── ui/                      # Menú, HUD, pausa
└── debug/                   # FPS, benchmark, perfilado
```
