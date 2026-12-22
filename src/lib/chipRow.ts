/**
 * Which of the composer's chips its row has room for. The row is one line:
 * the paper clip, the chips, the plus, what the context takes, and Send at
 * its end. What does not fit goes behind the plus, which then counts it, so
 * a chip is either in the row or in the plus's menu. The model and account
 * names can be cut short, as can the mode while the session reads only.
 *
 * The widths are measured by the composer; what is worked out here is which
 * go first.
 */

/**
 * The chips in the order they leave the row, the first to go first. A
 * switch a harness has beyond the settings every harness shares goes before
 * any of these. The context share goes after auto-resume, and the model's
 * name is cut short before the mode goes. The model never does.
 */
const LEAVES = ["resume", "context", "effort", "workflow", "agent"] as const;

/** The mode's, which says what the session may do unasked, goes last. */
const LAST = "mode";

export interface RowChip {
  key: string;
  /** How wide it is whole. */
  width: number;
  /** Its value is away from its default. One that is not stands in the row
      only while the row is in use, goes before any that is, and is not
      counted. */
  set: boolean;
  /** For one that never leaves the row: how wide it is without the words
      it can do without, which go before anything else. */
  stays?: { brief: number };
}

export interface Row {
  /** How wide the row is. */
  room: number;
  /** The space between two things in it. */
  gap: number;
  /** How wide what never leaves it is: the paper clip, Send, and Stop. */
  always: number[];
  /** A new chat's account, whole. It stays beside the model. */
  account?: number | null;
  /** Every chip that would show but the model's, in the order they show. */
  chips: RowChip[];
  /** The model's, whole and at its narrowest. */
  model: { width: number; least: number };
  /** The plus alone, and with a count beside it. */
  plus: { bare: number; counting: number; digit: number };
  /** Whether the plus is there with every chip in the row. */
  offers: boolean;
  /** What the context takes; null while nothing is known of it. */
  context: number | null;
  /** The words on a model the next turn runs on; null for none. */
  after: number | null;
}

export interface Fitted {
  /** The chips behind the plus. */
  behind: string[];
  /** How many of them are set, which is what the plus counts. */
  count: number;
  context: boolean;
  after: boolean;
  /** The model's name is cut short. */
  short: boolean;
  /** The chip that stays goes without the words it can do without. */
  brief: boolean;
  /** The chip that stays is cut short too. */
  cut: boolean;
}

export function fitRow(row: Row): Fitted {
  const fitted: Fitted = { behind: [], count: 0, context: row.context !== null, after: row.after !== null, short: false, brief: false, cut: false };
  // A row that is not drawn has no width, and nothing to leave it for.
  if (row.room <= 0) return fitted;

  const width = (chip: RowChip) => (fitted.brief && chip.stays !== undefined ? chip.stays.brief : chip.width);
  const fits = (model: number) => {
    const inRow = row.chips.filter((chip) => !fitted.behind.includes(chip.key));
    const parts = [...row.always, model, ...inRow.map((chip) => width(chip))];
    if (row.account != null) parts.push(row.account);
    if (fitted.count > 0) {
      const extra = String(fitted.count).length - 1;
      parts.push(row.plus.counting + extra * row.plus.digit);
    } else if (row.offers || fitted.behind.length > 0) parts.push(row.plus.bare);
    if (fitted.context) parts.push(row.context ?? 0);
    if (fitted.after) parts.push(row.after ?? 0);
    const taken = parts.reduce((sum, part) => sum + part, 0) + row.gap * (parts.length - 1);
    return taken <= row.room + 0.1;
  };
  const leave = (key: string) => {
    if (key === "context") fitted.context = false;
    const chip = row.chips.find((known) => known.key === key);
    if (chip === undefined || chip.stays !== undefined || fitted.behind.includes(key)) return;
    fitted.behind.push(key);
    if (chip.set) fitted.count += 1;
  };

  const settings: readonly string[] = [...LEAVES, LAST];
  const last = (chips: RowChip[]) => chips.map((chip) => chip.key).reverse();
  const unset = last(row.chips.filter((chip) => !chip.set));
  const switches = last(row.chips.filter((chip) => chip.set && !settings.includes(chip.key)));
  if (fits(row.model.width)) return fitted;
  fitted.after = false;
  if (row.chips.some((chip) => chip.stays !== undefined)) {
    if (fits(row.model.width)) return fitted;
    fitted.brief = true;
  }
  for (const key of [...unset, ...switches, ...LEAVES]) {
    if (fits(row.model.width)) return comeBack();
    leave(key);
  }
  if (fits(row.model.width)) return comeBack();
  if (!fits(row.model.least)) leave(LAST);
  fitted.short = !fits(row.model.width);
  fitted.cut = !fits(row.model.least) && (row.account != null || row.chips.some((chip) => chip.stays !== undefined));
  return fitted;

  /** The context, and then the words on the next turn's model, have the
      room the chips that left after them made, where they fit beside the
      model's whole name. */
  function comeBack() {
    for (const part of ["context", "after"] as const) {
      if (fitted[part] || row[part] === null) continue;
      fitted[part] = true;
      if (!fits(row.model.width)) fitted[part] = false;
    }
    return fitted;
  }
}
