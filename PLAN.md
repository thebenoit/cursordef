# cursordef — Définition sémantique au surlignage

> Surligne un mot ou une phrase n'importe où (navigateur, Slack, PDF, courriel…) → une bulle affiche sa définition **dans le contexte**, en temps réel.

---

## 1. Décisions prises

| Sujet | Décision |
|---|---|
| Forme | App de bureau installable (pas un MCP : un serveur MCP ne peut pas observer la souris ni afficher d'UI ; il ne répond qu'aux appels d'un client IA) |
| Plateformes | macOS **et** Windows, développés en parallèle |
| Stack | **Tauri v2** (cœur Rust + UI TypeScript), gestionnaire de paquets **pnpm** |
| Déclencheur | **Les deux**, configurable : raccourci global **et** automatique au relâchement de la souris |
| Langue de la définition | Même langue que le texte surligné |
| Source des définitions | **Hybride** : glossaire d'abord → IA pour les mots absents du glossaire |
| Mot présent dans le glossaire | Afficher le glossaire + bouton « Expliquer en contexte » (appel IA à la demande) |
| Fournisseur IA | Configurable, endpoint compatible OpenAI. Défaut : **DeepSeek**. Aussi possible : Ollama local, autre fournisseur |
| Stockage local | **SQLite** (FTS5) : glossaire synchronisé + cache des définitions IA |
| Édition du glossaire partagé | **Toi seulement** |
| Signature | Oui, dès le départ (Apple Developer ID + certificat Windows) |
| Machine Windows de test | Disponible |

## 2. Questions encore ouvertes (à trancher avant la phase concernée)

- [ ] **Source partagée du glossaire** (phase 5). Comme toi seul édites, options :
  - **A. Endpoint sur ton serveur** (`GET /glossary?since=<version>` → JSON versionné). *Recommandé* : tu contrôles tout, l'app ne fait que lire.
  - B. Fichier JSON dans un repo GitHub (raw URL). Le plus simple, zéro serveur.
  - C. Base hébergée (Turso/libSQL, Supabase). Utile seulement si d'autres éditent plus tard.
- [ ] **Clé IA** : chaque utilisateur met sa clé (BYOK) **ou** un relais sur ton serveur qui garde ta clé (avec limite d'usage par utilisateur). Ne **jamais** embarquer une clé dans l'app distribuée.
- [ ] **Mises à jour automatiques** de l'app (plugin updater Tauri) : oui/non ?
- [ ] **Télémétrie / logs d'erreurs** : aucune, ou opt-in ?
- [ ] **Liste d'apps exclues** par défaut (gestionnaires de mots de passe, banque…) ?

## 3. Architecture

```
┌──────────── App Tauri (barre de menus / zone de notification) ────────────┐
│                                                                            │
│  Déclencheurs ──► Capture sélection ──► Résolveur de définition ──► Bulle  │
│  (raccourci,       (Accessibilité /       1. glossaire SQLite              │
│   mouse-up)         UI Automation,        2. cache IA SQLite               │
│                     repli copie)          3. appel IA (streaming)          │
│                                                                            │
│  Réglages (UI) ── Trousseau OS (clé API) ── Synchro glossaire (serveur)    │
└────────────────────────────────────────────────────────────────────────────┘
```

### Modules Rust (`src-tauri/src/`)

Chaque module = une responsabilité, fonctions courtes (≤ 15–20 lignes), noms explicites (ex. `captureSelectedTextWithContext`, pas `process`), commentaires sur chaque bloc.

| Module | Rôle |
|---|---|
| `triggers/hotkey.rs` | Enregistre/désenregistre le raccourci global |
| `triggers/mouse_release.rs` | Écoute globale fin de glisser / double-clic, avec anti-rebond |
| `capture/mod.rs` | Interface commune `SelectionCapture` → `{ text, context, app_id, screen_position }` |
| `capture/macos_accessibility.rs` | `AXSelectedText` + texte autour via `AXValue`/`AXSelectedTextRange` |
| `capture/windows_ui_automation.rs` | `IUIAutomation` + `TextPattern.GetSelection` |
| `capture/clipboard_fallback.rs` | Sauvegarde presse-papier → simule ⌘C/Ctrl+C → lit → **restaure** |
| `glossary/store.rs` | Accès SQLite (recherche exacte, normalisée, FTS5) |
| `glossary/sync.rs` | Synchro incrémentale depuis la source partagée |
| `ai/client.rs` | Client HTTP compatible OpenAI, streaming SSE |
| `ai/prompt.rs` | Construction du prompt (texte + contexte + langue) |
| `ai/cache.rs` | Cache des définitions IA (clé = terme normalisé + hash du contexte) |
| `resolver.rs` | Orchestration : glossaire → cache → IA |
| `secrets.rs` | Clé API dans Trousseau macOS / Gestionnaire d'identification Windows |
| `settings.rs` | Réglages persistants |
| `privacy.rs` | Filtres : champs mot de passe, apps exclues, longueur max |

### UI (`src/`, TypeScript)

- `popup/` : bulle flottante (sans bordure, toujours au-dessus, près du curseur, ne vole pas le focus), affichage en streaming, Échap/clic extérieur pour fermer, bouton « Expliquer en contexte », bouton copier.
- `settings/` : raccourci, mode de déclenchement, fournisseur IA (URL de base, modèle, clé), apps exclues, URL du glossaire, bouton « tester la connexion ».
- `onboarding/` : guide la permission Accessibilité (macOS) au premier lancement.

### Dépendances à évaluer (vérifier versions et maintenance avant d'ajouter)

- Plugins Tauri : `global-shortcut`, `clipboard-manager`, `store`, `updater`, `single-instance`, `autostart`.
- Rust : `rusqlite` (feature `bundled`, FTS5), `reqwest` (streaming), `keyring`, `enigo` (simuler la copie), `rdev` ou hook natif (souris globale), `windows` (UI Automation), `accessibility-sys`/`core-foundation` (macOS), `whatlang` (détection de langue), `unicode-normalization`.
- Évaluer aussi le crate `get-selected-text` (fait déjà AX + repli presse-papier) avant d'écrire le nôtre.

## 4. Données (SQLite local)

```sql
-- Glossaire synchronisé depuis la source partagée
CREATE TABLE glossary_terms (
  id            TEXT PRIMARY KEY,
  term          TEXT NOT NULL,
  term_normalized TEXT NOT NULL,      -- minuscules, sans accents, singulier simple
  language      TEXT NOT NULL,        -- 'fr', 'en', ...
  definition    TEXT NOT NULL,
  aliases       TEXT,                 -- JSON array : ["cap tables", "table de capitalisation"]
  updated_at    INTEGER NOT NULL,
  deleted       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_glossary_normalized ON glossary_terms(term_normalized, language);
CREATE VIRTUAL TABLE glossary_fts USING fts5(term, aliases, definition, content='glossary_terms');

-- Cache des définitions générées par l'IA
CREATE TABLE ai_definition_cache (
  cache_key     TEXT PRIMARY KEY,     -- hash(term_normalized + language + context_hash + model)
  term          TEXT NOT NULL,
  definition    TEXT NOT NULL,
  model         TEXT NOT NULL,
  created_at    INTEGER NOT NULL
);

-- Métadonnées de synchro
CREATE TABLE sync_state (key TEXT PRIMARY KEY, value TEXT NOT NULL);  -- ex. glossary_version
```

Ordre de recherche : correspondance exacte normalisée → alias → FTS5 (seuil de pertinence) → cache IA → appel IA.

## 5. Contrat de synchro du glossaire (si option A, ton serveur)

```
GET /glossary?since=<version>
Authorization: Bearer <jeton lecture>   (optionnel)

200 → {
  "version": 42,
  "terms": [ { "id", "term", "language", "definition", "aliases", "updated_at", "deleted" } ]
}
```

- Synchro au démarrage + toutes les X minutes + bouton manuel.
- Incrémentale (`since`), suppressions logiques (`deleted`).
- Hors-ligne : l'app fonctionne avec la dernière copie locale.
- Côté serveur : une petite interface d'édition pour toi seul.

## 6. Appel IA

- Endpoint compatible OpenAI : `POST {base_url}/chat/completions` avec `stream: true`.
- DeepSeek : vérifier l'URL de base et le nom du modèle dans leur doc officielle au moment de coder (ne pas se fier à la mémoire).
- Ollama local : `http://localhost:11434/v1`, sans clé.
- Prompt système (ébauche) :
  > Tu expliques des termes à un entrepreneur pressé. Réponds dans la langue `{lang}`. Donne la définition du terme **tel qu'utilisé dans ce contexte**, en 1–3 phrases simples, puis un exemple court si utile. Pas de préambule.
- Entrée : `terme`, `contexte` (phrase(s) autour, tronqué à ~500 caractères), `lang`.
- Délais : timeout de connexion 5 s, annulation si une nouvelle sélection arrive ou si la bulle est fermée.

## 7. Cas limites à gérer explicitement

**Capture**
- Aucune sélection / sélection vide ou seulement des espaces → ne rien faire.
- Sélection très longue (> N mots, ex. 30) → proposer « résumer » ou ignorer.
- App qui n'expose pas l'Accessibilité (Electron, certains Chrome, Java) → repli presse-papier.
- Repli presse-papier : restaurer **tous** les formats (images, fichiers, RTF), pas seulement le texte ; ne pas écraser si l'utilisateur copie pendant ce temps.
- **Champ mot de passe** (`AXSecureTextField`, `IsPassword` UIA) → ne jamais capturer.
- Apps exclues (gestionnaires de mots de passe, etc.).
- PDF, images (texte non sélectionnable) → hors V1 (OCR plus tard).
- Plusieurs écrans, écrans à résolutions différentes (Retina / mise à l'échelle Windows) → positionner la bulle correctement et dans les limites de l'écran.

**Déclenchement automatique**
- Anti-rebond (~300 ms) ; ignorer si la sélection est identique à la précédente.
- Ignorer les sélections faites pour copier-coller (option : exiger un délai d'immobilité).
- Ne pas déclencher pendant un glisser-déposer de fichiers.
- Désactivation rapide (raccourci ou menu « Pause »).

**IA / réseau**
- Hors-ligne, timeout, 401 (clé invalide), 429 (limite), 5xx → message clair dans la bulle, jamais de plantage.
- Streaming interrompu → afficher ce qui a été reçu + « réessayer ».
- Clé absente → la bulle propose d'ouvrir les réglages.
- Réponse vide ou hors sujet → bouton « régénérer ».

**Glossaire**
- Accents, majuscules, pluriels, ponctuation autour du mot (« (burn rate), » → `burn rate`).
- Même terme dans plusieurs langues.
- Synchro échouée ou JSON invalide → garder la version locale, journaliser.

**Système**
- Permission Accessibilité refusée/révoquée (macOS) → détecter et guider.
- Raccourci déjà pris par une autre app → avertir et proposer un autre.
- Une seule instance de l'app.
- Lancement au démarrage (optionnel).

## 8. Sécurité et vie privée

- Clé API uniquement dans le trousseau de l'OS, jamais en clair ni dans les logs.
- Le texte surligné part chez le fournisseur IA : l'indiquer clairement à l'installation ; mode « glossaire seulement » disponible.
- Aucune capture dans les champs de mot de passe ni dans les apps exclues.
- Si relais serveur : authentification par utilisateur + limite de débit.

## 9. Tests (beaucoup, c'est voulu)

**Unitaires (Rust)**
- Normalisation des termes (accents, casse, ponctuation, pluriels simples).
- Recherche glossaire : exacte, alias, FTS, absente, supprimée logiquement.
- Construction du prompt (langue, troncature du contexte, caractères spéciaux).
- Parsing du streaming SSE (morceaux partiels, `[DONE]`, erreurs au milieu).
- Gestion des erreurs HTTP (401, 429, 500, timeout).
- Clé de cache (même terme + contexte différent = entrée différente).
- Synchro : incrémentale, suppressions, réponse invalide, hors-ligne.
- Filtres vie privée (champ mot de passe, app exclue, longueur max).
- Anti-rebond du déclencheur automatique.
- Sauvegarde/restauration du presse-papier (multi-formats).

**Intégration**
- Résolveur complet avec un faux serveur IA (mock HTTP) et un SQLite temporaire.
- Synchro contre un faux serveur de glossaire.

**Manuels / E2E (checklist par OS)**
- Capture dans : Safari, Chrome, Firefox, Slack, Notes, Word, Outlook, VS Code, Aperçu/PDF, Terminal.
- Raccourci et mode auto ; multi-écrans ; mode sombre ; mise à l'échelle Windows 125/150 %.

## 10. Distribution et signature

- **GitHub Actions** (`tauri-apps/tauri-action`) : matrice `macos-latest` (universal : Apple Silicon + Intel) et `windows-latest`, construit `.dmg` et `.msi`/`.exe` à chaque tag.
- **macOS** : certificat *Developer ID Application* + **notarisation** Apple. Secrets GitHub : certificat (base64), mot de passe du certificat, Apple ID, mot de passe d'app, Team ID. Une app signée est aussi nécessaire pour que la permission Accessibilité persiste entre les mises à jour.
- **Windows** : certificat de signature de code (OV/EV) ou Azure Trusted Signing. Sans ça : avertissement SmartScreen.
- Mises à jour : plugin `updater` de Tauri avec clés de signature des mises à jour (si retenu).

## 11. Phases et checklist

### Phase 0 — Environnement
- [ ] Installer Rust (`rustup`), Node, pnpm, Xcode CLT (macOS) / Visual Studio Build Tools + WebView2 (Windows).
- [ ] `pnpm create tauri-app` (Tauri v2, TypeScript).
- [ ] Mettre en place lint/format (clippy, rustfmt, eslint, prettier) et CI qui lance les tests.

### Phase 1 — Preuve de concept (Mac + Windows)
- [ ] App en barre de menus / zone de notification, sans fenêtre principale.
- [ ] Raccourci global → capture de la sélection (Accessibilité/UIA + repli presse-papier).
- [ ] Bulle près du curseur affichant le texte capturé.
- [ ] Onboarding permission Accessibilité (macOS).

### Phase 2 — IA
- [ ] Client compatible OpenAI avec streaming ; DeepSeek par défaut.
- [ ] Clé dans le trousseau ; écran de réglages fournisseur + « tester la connexion ».
- [ ] Détection de langue + prompt contextuel.
- [ ] Gestion d'erreurs dans la bulle.

### Phase 3 — Glossaire local
- [ ] Schéma SQLite + migrations.
- [ ] Normalisation + recherche (exacte, alias, FTS5).
- [ ] Résolveur glossaire → cache → IA ; bouton « Expliquer en contexte ».

### Phase 4 — Déclenchement automatique
- [ ] Écoute globale de la souris, anti-rebond, filtres.
- [ ] Réglage du mode + « Pause ».

### Phase 5 — Glossaire partagé
- [ ] Trancher la source (section 2).
- [ ] Endpoint + interface d'édition côté serveur.
- [ ] Synchro incrémentale côté app.

### Phase 6 — Distribution
- [ ] Certificats Apple + Windows, secrets GitHub.
- [ ] Workflow de build/signature/notarisation.
- [ ] Mises à jour automatiques (si retenu).
- [ ] Test d'installation sur une machine vierge Mac et Windows.

### Phase 7 — Plus tard (hors V1)
- [ ] Serveur MCP « bonus » : expose la dernière sélection et le glossaire à Claude/Cursor.
- [ ] OCR pour texte non sélectionnable.
- [ ] Historique des définitions consultées.
- [ ] Linux.
