/**
 * The hints a conversation in the window may bring: a team's review, once
 * a turn left a change to look at, and the browser, once the user is back
 * from a page the session serves on this machine.
 */

import { isChat } from "$lib/chats.svelte";
import { core } from "$lib/core";
import type { HintId } from "$lib/hintRules";
import { linkOf, teamTakesNow } from "$lib/integrated.svelte";
import { runs } from "$lib/runs.svelte";
import { starterOf } from "$lib/senders.svelte";
import { sessions, type Session } from "$lib/sessions.svelte";
import { sameValue } from "$lib/sessionStorage";
import { switches } from "$lib/switches.svelte";
import { onlyItsOwn, reviewTeam, turnForReview } from "$lib/teamHint";
import { STARTERS } from "$lib/teamStarters";
import { anyTeamLines } from "$lib/teamSwitch.svelte";
import { loadProjectTeams, teams, teamsFor } from "$lib/teams.svelte";

/** A hint whose moment has come. `key` tells one moment from the next. */
export interface Moment {
  hint: HintId;
  key: string;
  words: string;
  /** Asked just before it shows, where only the core can tell. */
  sure?: () => Promise<boolean>;
  run: () => void;
}

/** The host and port of an address served on this machine, or null. */
export function localHost(href: string): string | null {
  try {
    const url = new URL(href);
    return url.hostname === "localhost" || url.hostname === "127.0.0.1" ? url.host : null;
  } catch {
    return null;
  }
}

/** A link to this machine opened in the usual browser, and the return
    from there. */
export class LocalPage {
  #opened: string | null = null;
  #left = false;
  /** The address of the page the user is back from. */
  back = $state<string | null>(null);

  opened(href: string) {
    this.forget();
    if (localHost(href) !== null) this.#opened = href;
  }

  /** Chord went behind another app. */
  left() {
    if (this.#opened !== null) this.#left = true;
  }

  returned() {
    if (this.#left) this.back = this.#opened;
  }

  /** The moment is over: a turn began, or another session is on screen. */
  forget() {
    this.#opened = null;
    this.#left = false;
    this.back = null;
  }
}

/** Whether anything on this machine tells that the user has led a team or
    set one up. */
function knowsTeams(): boolean {
  return (
    sessions.all.some((session) => session.team !== null) ||
    Object.values(runs.of).some((run) => run !== null) ||
    anyTeamLines() ||
    (teams.file !== undefined &&
      (teams.file.length < STARTERS.length ||
        teams.file.some((team) => !STARTERS.some((starter) => sameValue($state.snapshot(team), starter)))))
  );
}

/** The conversation and folder where the turn `ended` is one a team could
    review, whoever the user is, or null. */
function reviewable(session: Session, ended: number | null) {
  const link = linkOf(session.key);
  if (ended === null || link === null || !switches.agents) return null;
  if (session.delegated || session.team !== null || session.workflow !== null || starterOf(session.key) !== null || isChat(session)) return null;
  if (session.background.length > 0 || !teamTakesNow(session.key)) return null;
  const folder = session.startIn ?? session.project;
  return turnForReview(link.conversation, folder) === ended ? { conversation: link.conversation, folder } : null;
}

/** Whether the team hint's moment has come to somebody who knows teams, so
    it has nothing to say on any device. */
export const teamKnown = (session: Session, ended: number | null): boolean => reviewable(session, ended) !== null && knowsTeams();

/** The team hint's moment for the session, once the turn `ended` did so
    while the window watched. */
export function teamMoment(session: Session, ended: number | null, take: (team: string) => void): Moment | null {
  const found = reviewable(session, ended);
  if (ended === null || found === null || knowsTeams()) return null;
  const { conversation, folder } = found;
  // Read as the hint comes, so the click takes the team that was there then.
  let team: string | null = null;
  return {
    hint: "team",
    key: `team ${ended}`,
    words: "Have a team review this before you commit",
    sure: async () => {
      if (teams.byProject[session.project] === undefined) await loadProjectTeams(session.project);
      team = reviewTeam(teamsFor(session.project))?.name ?? null;
      if (team === null) return false;
      try {
        return onlyItsOwn(conversation, ended, folder, await core().gitStatus(folder));
      } catch {
        return false;
      }
    },
    run: () => {
      if (team !== null) take(team);
    },
  };
}

/** The browser hint's moment, for a page the user is back from. */
export function browserMoment(page: string | null, show: (url: string) => void): Moment | null {
  const host = page === null ? null : localHost(page);
  if (page === null || host === null) return null;
  return {
    hint: "browser",
    key: `browser ${page}`,
    words: `Open ${host} beside this conversation`,
    run: () => show(page),
  };
}
