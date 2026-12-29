import { words, type Phone } from "./phone";
import { projectCall, ProjectError, type Choices, type Place, type Project } from "./projects.svelte";

export interface Folder { name: string; kind: "git" | "folder" | "project" | "place"; count?: number }

/** A folder as the computer told of it when it was picked. It is no project
    until a session starts there. */
export interface PickedFolder extends Project {
  path: string;
  label: string;
  stamp: string;
  has: Record<string, string[]>;
  trusted: string[];
  scope: Record<string, string>;
  /** What it has for agents is no longer what the person was shown. */
  changed?: boolean;
}

export interface Shelf {
  place: Place;
  folders?: Folder[];
  /** The computer has more folders here than it tells of. */
  cut?: boolean;
  /** Why the last look failed. */
  kind?: string;
  message?: string;
}

/** Why a folder that was tapped could not be picked. */
export interface Missed { kind: string; name: string; label: string; message: string }

export interface SavedFinding { path: string; query: string; top: number }

/** Whether `path` is the entry `name` of the folder `parent`. Paths are the
    computer's own, so they are compared here and never put together. */
export function holds(parent: string, name: string, path: string) {
  return path.startsWith(parent) && path.slice(parent.length).replace(/^[/\\]/, "") === name;
}

/** One visit to Open a folder. A new visit is a new object, so an answer to
    an earlier one finds nobody to tell. */
export class Finding {
  shelves = $state.raw<Shelf[]>();
  path = $state("");
  query = $state("");
  /** Why the places could not be read. */
  error = $state("");
  missed = $state.raw<Missed>();
  picking = $state.raw<{ path: string; name: string }>();
  /** How far the list is scrolled. */
  top = 0;
  #loading: Promise<void> | undefined;
  #looks = new Map<string, Promise<void>>();

  constructor(public machine: string, saved?: SavedFinding) {
    if (saved) Object.assign(this, { path: saved.path, query: saved.query, top: saved.top });
  }

  here = $derived(this.shelves?.find(shelf => shelf.place.path === this.path));

  saved(): SavedFinding {
    return { path: this.path, query: this.query, top: this.top };
  }

  /** Reads the places, then what is in each, the one on screen first. What
      was read already stays as it is, so no row moves under a finger. */
  load(phone: Phone) {
    this.#loading ??= this.#load(phone).finally(() => { this.#loading = undefined; });
    return this.#loading;
  }

  async #load(phone: Phone) {
    if (!await this.#places(phone)) return;
    await this.look(phone, this.path, false);
    for (const { place } of this.shelves ?? []) await this.look(phone, place.path, false);
  }

  async #places(phone: Phone) {
    this.error = "";
    try {
      const { places } = await projectCall<Choices>(phone, this.machine, { op: "choices" });
      const old = this.shelves ?? [];
      const left = this.here?.place.label;
      this.shelves = places.map(place => ({ ...old.find(shelf => shelf.place.path === place.path), place }));
      if (!this.here) {
        this.path = places[0]?.path ?? "";
        if (left) this.missed = { kind: "place", name: left, label: left, message: "" };
      }
      return true;
    } catch (error) {
      this.error = words(error);
      return false;
    }
  }

  go(path: string) {
    this.path = path;
    this.query = "";
    this.missed = undefined;
  }

  #set(path: string, told: Omit<Shelf, "place">) {
    this.shelves = this.shelves?.map(shelf => shelf.place.path === path ? { place: shelf.place, ...told } : shelf);
  }

  /** Two looks at one place at a time would only wait on the same disk. */
  look(phone: Phone, path: string, again = true): Promise<void> {
    const under = this.#looks.get(path);
    if (under) return under;
    const shelf = this.shelves?.find(shelf => shelf.place.path === path);
    if (!shelf || (!again && shelf.folders)) return Promise.resolve();
    this.#set(path, { folders: shelf.folders, cut: shelf.cut });
    const look = this.#look(phone, path).finally(() => this.#looks.delete(path));
    this.#looks.set(path, look);
    return look;
  }

  async #look(phone: Phone, path: string) {
    try {
      const { folders, cut } = await projectCall<{ folders: Folder[]; cut: boolean }>(phone, this.machine, { op: "folders", path });
      this.#set(path, { folders, cut });
    } catch (error) {
      const kind = error instanceof ProjectError ? error.kind : "failed";
      const shelf = this.shelves?.find(shelf => shelf.place.path === path);
      // Names read before a lost connection can still be tapped after it.
      this.#set(path, { kind, message: words(error), ...(kind === "failed" ? { folders: shelf?.folders, cut: shelf?.cut } : {}) });
      // The place itself has gone. Another may stand on screen from here.
      if ((kind === "gone" || kind === "invalidPlace") && await this.#places(phone) && this.path !== path) void this.look(phone, this.path, false);
    }
  }

  /** The folder as it can be picked, or nothing where it cannot. */
  async pick(phone: Phone, place: Place, name: string): Promise<PickedFolder | undefined> {
    if (this.picking) return;
    this.missed = undefined;
    this.picking = { path: place.path, name };
    try {
      return await inspect(phone, this.machine, place.path, name, place.label);
    } catch (error) {
      const kind = error instanceof ProjectError ? error.kind : "failed";
      this.missed = { kind, name, label: place.label, message: words(error) };
      if (kind === "gone" || kind === "invalidName" || kind === "invalidPlace") {
        const shelf = this.shelves?.find(shelf => shelf.place.path === place.path);
        this.#set(place.path, { cut: shelf?.cut, folders: shelf?.folders?.filter(folder => folder.name !== name) });
        void this.look(phone, place.path);
      }
    } finally {
      this.picking = undefined;
    }
  }
}

export async function inspect(phone: Phone, machine: string, path: string, name: string, label: string): Promise<PickedFolder> {
  const { value, agents, signedOut, stamp, has, trusted, scope } =
    await projectCall<PickedFolder>(phone, machine, { op: "folder", path, name });
  return { path, name, label, value, agents, signedOut, stamp, has, trusted, scope };
}
