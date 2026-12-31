// Worlds kept to come back to them, see saves.rs. A save holds the settings of a world, its sketch and the view:
// the world itself is made again.

const savesModal = document.getElementById("savesModal");
const saveName = document.getElementById("saveName");
const saveList = document.getElementById("saveList");
let saves = [];

async function askSaves(url, options) {
  const res = await fetch(url, options);
  const answer = await res.json();
  if (!res.ok) throw new Error(answer.error ?? `erreur ${res.status}`);
  return answer;
}

async function orAlert(what, action) {
  try {
    await action();
  } catch (error) {
    alert(`${what} impossible :\n\n${error.message}`);
  }
}

async function refreshSaves() {
  saves = await askSaves("/api/saves");
  saveList.replaceChildren(...saves.map((save) => {
    const row = document.createElement("li");
    const text = document.createElement("div");
    const name = document.createElement("strong");
    name.textContent = save.name;
    const about = document.createElement("small");
    const date = new Date(save.saved_at).toLocaleString("fr-FR", { dateStyle: "medium", timeStyle: "short" });
    about.textContent = `${date} · ${save.drawn ? "monde dessiné" : "monde au hasard"} · graine ${save.seed}`;
    text.append(name, about);
    const button = (label, style, action) => {
      const b = document.createElement("button");
      b.className = style;
      b.textContent = label;
      b.setAttribute("aria-label", `${label} ${save.name}`);
      b.addEventListener("click", action);
      return b;
    };
    row.append(
      text,
      button("Ouvrir", "btn-primary", () => orAlert("Ouverture", () => openSave(save))),
      button("Supprimer", "btn-secondary", () => orAlert("Suppression", () => deleteSave(save))),
    );
    return row;
  }));
  document.getElementById("noSaves").classList.toggle("hidden", saves.length > 0);
}

async function saveWorld() {
  const name = saveName.value.trim();
  if (!name) return;
  await refreshSaves(); // another window may have saved meanwhile
  const old = saves.find((s) => s.name === name);
  if (old && !confirm(`Remplacer la sauvegarde « ${name} » par le monde affiché ?`)) return;
  await askSaves(`/api/save?ver=${state.version}${old ? `&id=${old.id}` : ""}`, {
    method: "PUT",
    body: JSON.stringify({ name, ...currentView() }),
  });
  await refreshSaves();
}

async function deleteSave(save) {
  if (!confirm(`Supprimer définitivement « ${save.name} » ?`)) return;
  await askSaves(`/api/save?id=${save.id}`, { method: "DELETE" });
  await refreshSaves();
}

async function openSave({ id, name }) {
  if (!mayLoseEdits()) return;
  const saved = await askSaves(`/api/save?id=${id}`);
  closeSaves();
  clearTimeout(state.debounceTimer);
  stopTimelinePlayback();
  if (!(await remakeWorld(saved.params))) return;
  saveName.value = name;
  showView(saved);
  // "Dessiner" must show the sketch of this world, not a later draft made from it.
  loadDraft();
  sketch.world = "";
  saveDraft();
}

function closeSaves() {
  savesModal.classList.add("hidden");
}

document.getElementById("btnSaves").addEventListener("click", () => {
  savesModal.classList.remove("hidden");
  state.keysDown.clear();
  saveName.focus();
  orAlert("Lecture des sauvegardes", refreshSaves);
});
for (const id of ["btnCloseSaves", "savesBackdrop"]) document.getElementById(id).addEventListener("click", closeSaves);
document.getElementById("saveForm").addEventListener("submit", (e) => {
  e.preventDefault();
  orAlert("Sauvegarde", saveWorld);
});
// The shortcuts of the globe must not see these keys.
savesModal.addEventListener("keydown", (e) => {
  e.stopPropagation();
  if (e.key === "Escape") closeSaves();
});
