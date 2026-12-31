import { loginUnread, readLoginStore, sessionDir } from "$lib/logins.svelte";
import { harnessLabel } from "$lib/harness.svelte";
import { core, type HarnessId, type HistoryOf, type IntegratedHistory, type IntegratedSnapshot, type SessionFork } from "$lib/core";
import { withImagesOf } from "$lib/historyImages";
import { runOf } from "$lib/snapshotPlace";
import type { Conversation, Earlier, Run } from "$lib/conversation.svelte";
import type { Session } from "$lib/sessions.svelte";
import { workflowsKnown } from "$lib/workflows.svelte";
import { lineageOf } from "$lib/goingOn.svelte";

/**
 * What an integrated session said before this window took it up, read
 * from where its agent keeps it and laid in its thread above what is drawn,
 * with a line where this run of it began.
 *
 * A session started on a conversation it resumes draws that line at once
 * and goes on under it while the earlier messages are read; they fill in
 * above it. A window that takes up a session the core still runs waits a
 * while for them before it plays what it heard meanwhile, since what was
 * read holds part of this run too, and lays them above it all the same if
 * they take longer.
 */

/** How long a window that takes up a running session waits for what it
    said before. */
export const EARLIER_WAIT = 5000;

/** Why the earlier messages of a session that was spoken to are not
    drawn, when its agent's record of it holds none. */
export function nothingKept(agent: HarnessId): string {
  return `${harnessLabel(agent)}'s record of it holds no messages`;
}

type Page = Earlier & Pick<IntegratedHistory, "part">;

/** Walk backwards within each record before crossing to the preceding
    conversation. A cursor belongs only to the record that gave it. */
function precedingPages(
  conversation: Conversation,
  id: string,
  tail: Page | null,
  older: string[],
  read: (id: string, part: { before?: string }) => Promise<Page | null>,
): Conversation["earlierMore"] {
  const cursor = (page: Page | null) => page?.part?.before ? page.part.ids[0] : undefined;
  let source = id;
  let before = cursor(tail);
  const more = async (beforeLay?: () => void) => {
    if (conversation.earlierMoreLoading) return;
    conversation.earlierMoreLoading = true;
    conversation.earlierMoreWhy = null;
    try {
      const next = before ? source : older.at(-1);
      if (!next) return;
      const page = await read(next, { before });
      // A changed prefix can return a fresh tail. Never prepend it twice.
      if (before && (!page?.part || page.part.missing || cursor(page) === before))
        throw new Error("The earlier messages changed. Reopen the session to read them.");
      if (!before) older.pop();
      source = next;
      before = cursor(page);
      if (page) {
        beforeLay?.();
        conversation.lay(page, null);
      }
      conversation.earlierMore = before || older.length ? more : null;
    } catch (error) {
      conversation.earlierMoreWhy = error instanceof Error ? error.message : String(error);
    } finally {
      conversation.earlierMoreLoading = false;
    }
  };
  return before || older.length ? more : null;
}

/**
 * Reads what the session said before and lays it in its conversation once
 * read, with this run beginning where `run` says. Answers once it is laid,
 * or once `wait` is over. An agent whose history is not read, or a read
 * that fails, leaves the conversation saying it was not read, and why
 * where the read said. So does a read that finds nothing for a session
 * that was `spoken` to, which has something to find; for one that was not,
 * there is nothing to say.
 */
export function layEarlier(
  session: Session,
  conversation: Conversation,
  run: Run | null | Promise<Run | null>,
  wait = EARLIER_WAIT,
  spoken = true,
  /** For a fork nothing was said in, where it was forked: the items read
      end before the message it was forked before, or, for a fork from the
      end made again from the point it was first made at, at the time it
      was forked. A fork from the end with no such point goes on from the
      original's end as it is, and all of it is read. */
  forked: SessionFork | null = null,
  opening?: { login: Promise<unknown> },
): Promise<void> {
  const id = session.resumedFrom ?? session.id;
  // The chain is read as the start finds it, before taking it up can
  // drop an id that held nothing from it.
  const whole = id === null ? [] : lineageOf(id, session.project, Infinity);

  conversation.earlierMore = null;
  conversation.earlierMoreWhy = null;
  conversation.earlier = "loading";
  const laid = (async () => {
    let history: Earlier | null = null;
    let why: string | null = null;
    let showMore: Conversation["earlierMore"] = null;
    try {
      // The account's directory comes from the settings, which the window
      // has by the time it has their workflows. A resumed start waits for
      // them too; read before then, the agent's own directory would stand
      // in for the account's, and the session is not kept there.
      await workflowsKnown();
      if (opening) await opening.login;
      else if (loginUnread(session)) await readLoginStore(session.project);
      const configDir = sessionDir(session);
      // A newer core can verify existing links as history is requested.
      // Keep the window chain on older machines and during legacy import.
      const of = (sessionId: string): HistoryOf => ({
        agent: session.agent,
        project: session.project,
        cwd: session.startIn ?? undefined,
        session: sessionId,
        configDir,
      });
      const read = async (one: string, part?: { before?: string }) => {
        const source = of(one);
        const found = await core().integratedHistory({ ...source, imagesApart: true, ...(part && { part }) });
        return found && {
          ...found,
          cut: found.cut && !found.part?.before,
          items: found.items.map(item => ({ ...withImagesOf(item, source), conversationId: one })),
        };
      };
      const verifying = id !== null && (whole.length > 1 || run instanceof Promise)
        ? core().historyLineage?.(of(id)).catch(() => [])
        : undefined;
      const [verified, tail] = await Promise.all([verifying, opening && id !== null ? read(id, {}) : null]);
      const historyIds = verified && verified.length > 1 ? verified : whole;
      if (opening && id !== null) {
        history = tail;
        showMore = precedingPages(conversation, id, tail, historyIds.slice(0, -1), read);
      } else {
        const chain = historyIds.slice(-8);
        let remaining = historyIds.slice(0, -8);
        const more = async () => {
          if (conversation.earlierMoreLoading) return;
          conversation.earlierMoreLoading = true;
          conversation.earlierMoreWhy = null;
          try {
            const batch = remaining.slice(-8);
            const failed: unknown[] = [];
            const histories = await Promise.all(batch.map((one) => read(one).catch((error: unknown) => (failed.push(error), null))));
            // One that cannot be read is passed over, but where none can, as
            // with its machine away, the page stays to be asked for again.
            if (failed.length === batch.length) {
              const [first] = failed;
              conversation.earlierMoreWhy = first instanceof Error ? first.message : String(first);
              return;
            }
            remaining = remaining.slice(0, -batch.length);
            conversation.lay({ items: histories.flatMap(one => one?.items ?? []), cut: histories[0]?.cut ?? false }, null);
            conversation.earlierMore = remaining.length ? more : null;
          } finally { conversation.earlierMoreLoading = false; }
        };
        showMore = remaining.length ? more : null;
        if (id !== null) {
          // A conversation that went on from notes draws the ones it went on
          // from above its own, each read on its own; one that cannot be
          // read is passed over, and so is its own where nothing is kept of
          // it while one before it was read.
          const before = chain.slice(0, -1);
          const earlier = await Promise.all(before.map((one) => read(one).catch(() => null)));
          const items = earlier.flatMap((one) => one?.items ?? []);
          const own = await read(id).catch((error: unknown) => {
            if (items.length === 0) throw error;
            return { items: [], cut: false };
          });
          history =
            own === null || items.length === 0
              ? own
              : { ...own, items: [...items, ...own.items], cut: earlier[0]?.cut ?? own.cut };
        }
      }
    } catch (error) {
      history = null;
      why = typeof error === "string" ? error : error instanceof Error ? error.message : null;
    }
    if (history !== null && forked !== null && (forked.message !== undefined || forked.entry !== undefined)) {
      const { message, at } = forked;
      const cut = history.items.findIndex((item) =>
        message === undefined ? item.at > at : item.event.type === "message" && item.event.message === message,
      );
      if (cut >= 0) history = { ...history, items: history.items.slice(0, cut) };
    }
    const began = await Promise.resolve(run).catch(() => null);
    if (!spoken) conversation.lay(history ?? { items: [], cut: false }, began);
    else if (history === null) conversation.unread(why);
    else if (history.items.length === 0) conversation.unread(nothingKept(session.agent));
    else conversation.lay(history, began);
    conversation.earlierMore = showMore;
  })();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const waited = new Promise<void>((resolve) => {
    timer = setTimeout(resolve, wait);
  });
  return Promise.race([laid, waited]).finally(() => clearTimeout(timer));
}

/**
 * What a start of the session's agent does with what it said before: a
 * resumed session that was `spoken` to and whose thread holds nothing of
 * it yet, at most notes the window made, draws the line where this run
 * begins and reads it, without waiting for it; one whose earlier messages
 * are still being read, as after a restart, draws the line for them to go
 * above; and one whose thread goes on from a run drawn here, or that
 * nothing was said in, marks where this run begins under it.
 */
export function earlierAtStart(session: Session, conversation: Conversation, spoken = true) {
  const now = Date.now();
  if (session.resumedFrom === null) return;
  if (spoken && conversation.earlier === null && conversation.entries.every((entry) => entry.kind === "note")) {
    conversation.beganAbove(now);
    void layEarlier(session, conversation, { at: now, since: null });
  } else if (conversation.earlier === "loading") conversation.beganAbove(now);
  else conversation.beganHere(now);
}

/** What a start of a fork nothing was said in yet does with what it goes
    on from: draws the line where this run begins and reads the
    conversation it was forked from, as far as where it was forked, above
    it, as the fork drew it when it was made. */
export function earlierOfFork(session: Session, conversation: Conversation, fork: SessionFork) {
  if (conversation.earlier !== null || conversation.entries.some((entry) => entry.kind !== "note")) {
    conversation.beganHere(Date.now());
    return;
  }
  const now = Date.now();
  conversation.beganAbove(now);
  void layEarlier({ ...session, resumedFrom: fork.from }, conversation, { at: now, since: null }, EARLIER_WAIT, true, fork);
}

/** Where the run of a session being taken up began, by its snapshot. A
    snapshot that fails says nothing runs from before, so all that is read
    is from before, and no run has begun yet. */
export function runFrom(snapshot: Promise<IntegratedSnapshot>): Promise<Run | null> {
  return snapshot.then(runOf, () => ({ at: null, since: null }));
}
