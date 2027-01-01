# WorldForge

Un générateur de planètes pour Windows. Il simule la tectonique, l'érosion, les vents, les océans et le climat, puis affiche le monde obtenu en 3D, de l'orbite jusqu'au sol. Tu peux dessiner les continents, sculpter le résultat au pinceau, ou laisser Claude le faire.

![Le globe dans WorldForge](docs/globe.jpg)

![Le même monde, vu à 1 km du sol](docs/sol.jpg)

## Ce que ça fait

- **Génère une planète entière** à partir d'une graine : 5,9 millions de cellules d'environ 10 km pour une planète de la taille de la Terre. La même graine et les mêmes réglages redonnent toujours le même monde.
- **Simule au lieu de tirer au sort** : plaques, chaînes de montagnes, volcans, roches, rivières, lacs, glaciers, fjords, deltas, vents, courants marins, pluie, climats, biomes, sols et récifs.
- **Affiche 20 calques** : physique, altitude, plaques, roches, vents, pression, courants, température, climats de Köppen, biomes, végétation, hydrologie, érosion…
- **Descend jusqu'au sol** (environ 5 m), avec relief 3D, eau, nuages, brume, ombres et arbres.
- **Montre le sous-sol** : coupe géologique de 2 à 8 000 km de long, et vue écorchée jusqu'au noyau.
- **Exporte des cartes à plat** en PNG jusqu'à 4096 × 2048, en projection Robinson, Mollweide ou équirectangulaire.

| Carte physique | Biomes |
| --- | --- |
| ![Carte physique](docs/carte-physique.png) | ![Carte des biomes](docs/carte-biomes.png) |

### Régler

Cinq préréglages : Terrestre, Supercontinent, Monde-Océan, Monde Aride et Ère Glaciaire. Tu peux ensuite changer le nombre de plaques, la part de terres, la taille de la planète, l'érosion, la saison, l'inclinaison de l'axe, la température, l'humidité, etc.

### Dessiner et sculpter

- **Dessiner** : trace les terres, montagnes, archipels, fosses et biomes sur une carte plate, éventuellement d'après une image. WorldForge crée un monde qui suit ton croquis.
- **Sculpter** : sur le globe, un pinceau élève, abaisse, lisse ou accidente le relief, et ajoute ou retire arbres, herbe, rochers, neige, sable, lacs et biomes. Les rivières sont recalculées.
- **Mesurer** : une règle donne la distance entre deux points.
- **Sauvegarder** : les mondes sont gardés dans le dossier `mondes/`, et le dernier revient au lancement.

## Installer et lancer

Il n'y a pas encore de version toute prête : le programme se compile au premier lancement.

Il te faut :

- Windows 64 bits, avec Edge ou Chrome, et un processeur AVX2 (presque tous depuis 2015).
- [Rust](https://rustup.rs) et [llvm-mingw](https://github.com/mstorsjo/llvm-mingw/releases). Le projet est compilé avec Rust 1.101, cible `x86_64-pc-windows-gnullvm`. Le lanceur cherche llvm-mingw dans `%USERPROFILE%\.llvm-mingw\bin`, puis dans le `PATH`.
- 7 à 9 Go de mémoire libre pour un monde à 10 km.
- De préférence une carte NVIDIA (GTX 16, RTX 20 ou plus récente), qui accélère l'affichage et utilise 6 à 9 Go de sa mémoire. Sans elle, le processeur dessine tout.

Ensuite :

```powershell
git clone https://github.com/SlymZCore/worldforge.git
```

Puis double-clique sur `Lancer_WorldForge.bat`. La compilation prend quelques minutes la première fois ; ensuite, seul le code modifié est recompilé.

Sur un PC avec 48 Go de mémoire et une RTX 3090 Ti, un monde à 10 km se génère en 5 secondes environ.

## Utiliser avec Claude

WorldForge contient un serveur [MCP](https://modelcontextprotocol.io) : Claude peut créer, regarder et modifier le monde affiché à l'écran, et la fenêtre se met à jour toute seule. Il faut [Node.js](https://nodejs.org) 18 ou plus, rien d'autre à installer.

**Claude Code** : lance WorldForge, ouvre Claude Code dans le dossier du projet et accepte le serveur `worldforge`. Il est déjà déclaré dans `.mcp.json`. Pour l'avoir dans tous tes projets :

```powershell
claude mcp add --scope user worldforge -- node "C:\chemin\vers\worldforge\mcp\worldforge.mjs"
```

**Claude Desktop** : ajoute ceci à `claude_desktop_config.json`, puis redémarre Claude.

```json
{
  "mcpServers": {
    "worldforge": {
      "command": "node",
      "args": ["C:\\chemin\\vers\\worldforge\\mcp\\worldforge.mjs"]
    }
  }
}
```

Tu peux alors demander, par exemple :

- « Génère un monde océan un peu plus froid et montre-moi la carte. »
- « Ajoute une chaîne de montagnes au milieu du plus grand continent. »
- « Quel climat fait-il à 45° nord, 10° est ? »

| Outil | Rôle |
| --- | --- |
| `etat` | Réglages et statistiques du monde affiché |
| `prereglages` | Liste des préréglages |
| `generer` | Nouveau monde : préréglage, graine ou réglages précis |
| `peindre` | Coups de pinceau : relief, végétation, neige, sable, lacs, biomes |
| `annuler` | Retire les derniers coups de pinceau, les tiens compris |
| `sonder` | Altitude, climat, biome et roches d'un point |
| `voir_carte` | Image de la planète, dans le calque voulu |
| `sauvegarder` | Garde le monde affiché |

Si `generer` doit remplacer un monde dessiné ou retouché à la main, l'ancien est d'abord sauvegardé.

WorldForge n'écoute que sur ton ordinateur (`127.0.0.1:8088`). Si 8088 est déjà pris par un autre programme, il passe au port suivant : donne-le au serveur MCP avec la variable `WORLDFORGE_PORT`.

## Pour les développeurs

| Dossier | Contenu |
| --- | --- |
| `crates/world-core` | Sphère, bruit, réglages, croquis, types communs |
| `crates/world-sim` | Simulation : tectonique, érosion, climat, rivières, lacs |
| `crates/world-render` | Dessin des tuiles et des cartes, processeur et carte graphique |
| `crates/world-kernel` | Code de la carte graphique, compilé depuis les mêmes sources |
| `crates/world-app` | Serveur HTTP local, fenêtre, sauvegardes |
| `static` | Interface WebGL |
| `mcp` | Serveur MCP pour Claude, sans dépendance |
| `legacy` | Ancienne version, AethelForge |

```powershell
cargo test --release -- --test-threads=6
```

```powershell
node --test mcp/worldforge.test.mjs
```

Les tests de rendu demandent beaucoup de mémoire : ferme WorldForge avant, et garde peu de fils en parallèle.

- `world-app.exe --serveur` lance le serveur sans fenêtre.
- `WORLDFORGE_PORT` choisit le port, et lance aussi sans fenêtre.
- `WORLDFORGE_NO_CARD=1` se passe de la carte graphique, à la compilation comme au lancement.
