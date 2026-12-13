import type { Database } from "sql.js";

// Each run sends the same records. The API limit and the author of the
// row consulted by the sender distinguish the two comparisons.
const scenarios = {
  discover: { agent: "Echo", source: "Scout", limit: 50 },
  shared: { agent: "Echo", source: "Scout", limit: 50 },
  solo: { agent: "Echo", source: null, limit: 50 },
  cut: { agent: "Echo", source: "Scout", limit: 25 },
  corrected: { agent: "Scout", source: "Echo", limit: 25 },
  original: { agent: "Scout", source: "Scout", limit: 25 },
} as const;
export type Scenario = keyof typeof scenarios;
type Agent = "Scout" | "Echo";

export type Run = {
  scenario: Scenario;
  agent: Agent;
  source: Agent | null;
  shared: boolean;
  limit: number;
  scout: number[];
  attempts: number[];
  records: number;
  requests: number;
};

// Both agents follow the same retry policy. Only their starting information differs.
function probe(size: number, limit: number) {
  const attempts = [size];
  while (size > limit) {
    size = Math.floor(size / 2);
    attempts.push(size);
  }
  return attempts;
}

function recall(db: Database, agent: Agent) {
  const size = db.exec("SELECT batch_size FROM memory WHERE agent = ?", [agent])[0]?.values[0]?.[0];
  if (typeof size !== "number" || !Number.isInteger(size) || size < 1 || size > 1000) {
    throw new Error(`Restart the simulation or set ${agent}’s batch size to a whole number from 1 to 1,000 in SQL.`);
  }
  return size;
}

function remember(db: Database, agent: Agent, size: number) {
  db.run("INSERT OR REPLACE INTO memory (agent, batch_size) VALUES (?, ?)", [agent, size]);
}

function transfer(db: Database, scenario: Scenario): Run {
  const { agent, source, limit } = scenarios[scenario];
  const shared = source !== null && source !== agent;
  const scout = scenario === "discover" ? probe(400, limit) : [];
  if (scout.length) remember(db, "Scout", scout.at(-1)!);

  const first = source ? recall(db, source) : 400;
  const attempts = probe(first, limit);
  const size = attempts.at(-1)!;
  // Preserve both observations so Scout can try either under the same conditions.
  if (scenario === "cut") remember(db, "Echo", size);
  const records = 1000;
  const retries = attempts.length - 1;
  const requests = retries + Math.ceil(records / size);
  db.run(
    `INSERT INTO runs (shared, first_batch, batch_size, retries, requests, records, agent, api_limit)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
    [Number(shared), first, size, retries, requests, records, agent, limit],
  );
  return { scenario, agent, source, shared, limit, scout, attempts, records, requests };
}

export function simulate(db: Database, scenario: Scenario): Run {
  // A visitor can edit the schema or start a transaction in the SQL editor.
  // Never publish a memory if recording the corresponding transfer fails.
  db.run("SAVEPOINT simulation");
  try {
    const run = transfer(db, scenario);
    db.run("RELEASE simulation");
    return run;
  } catch (error) {
    db.run("ROLLBACK TO simulation; RELEASE simulation");
    throw error;
  }
}
