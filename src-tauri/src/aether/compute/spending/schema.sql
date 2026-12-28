CREATE TABLE IF NOT EXISTS compute_spend_limits (
  scope TEXT NOT NULL,
  currency TEXT NOT NULL CHECK(length(currency)=3),
  max_micro INTEGER NOT NULL CHECK(max_micro>=0),
  changed_ms INTEGER NOT NULL,
  PRIMARY KEY(scope,currency)
) STRICT;

CREATE TABLE IF NOT EXISTS compute_spend_rentals (
  token TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  offer TEXT NOT NULL,
  hours INTEGER NOT NULL CHECK(hours>0),
  price_micro_per_hour INTEGER NOT NULL CHECK(price_micro_per_hour>0),
  fixed_micro INTEGER NOT NULL CHECK(fixed_micro>=0),
  currency TEXT NOT NULL CHECK(length(currency)=3),
  max_micro INTEGER NOT NULL CHECK(max_micro>=0),
  est_micro INTEGER NOT NULL DEFAULT 0 CHECK(est_micro>=0),
  billed_micro INTEGER NOT NULL DEFAULT 0 CHECK(billed_micro>=0),
  deadline_ms INTEGER NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('intended','uncertain','active','stopped')),
  created_ms INTEGER NOT NULL,
  changed_ms INTEGER NOT NULL,
  gone_ms INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS compute_spend_rentals_currency_state ON compute_spend_rentals(currency,state,gone_ms);
CREATE INDEX IF NOT EXISTS compute_spend_rentals_provider_state ON compute_spend_rentals(provider,state,gone_ms);

CREATE TABLE IF NOT EXISTS compute_spend_credits (
  grant_id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  currency TEXT NOT NULL CHECK(length(currency)=3),
  amount_micro INTEGER NOT NULL CHECK(amount_micro>0),
  expires_ms INTEGER NOT NULL,
  coverage TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('pending','confirmed')),
  observed_ms INTEGER NOT NULL,
  covered_through_ms INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS compute_spend_credits_provider ON compute_spend_credits(provider,currency,state,expires_ms);

-- Additive ledger of dated manual balances; old confirmed grants remain readable
-- as their first snapshot until the operator records a newer reading.
CREATE TABLE IF NOT EXISTS compute_spend_credit_readings (
  grant_id TEXT NOT NULL REFERENCES compute_spend_credits(grant_id) ON DELETE RESTRICT,
  as_of_ms INTEGER NOT NULL,
  balance_micro INTEGER NOT NULL CHECK(balance_micro>=0),
  recorded_ms INTEGER NOT NULL,
  PRIMARY KEY(grant_id,as_of_ms)
) STRICT;

-- One provider bill can be imported repeatedly by the same external id without
-- double counting it. Its coverage cutoff says which snapshots already include it.
CREATE TABLE IF NOT EXISTS compute_spend_credit_bills (
  grant_id TEXT NOT NULL REFERENCES compute_spend_credits(grant_id) ON DELETE RESTRICT,
  bill_id TEXT NOT NULL UNIQUE,
  amount_micro INTEGER NOT NULL CHECK(amount_micro>=0),
  covered_through_ms INTEGER NOT NULL,
  observed_ms INTEGER NOT NULL,
  simulation_id TEXT NOT NULL,
  PRIMARY KEY(grant_id,bill_id),
  FOREIGN KEY(simulation_id) REFERENCES compute_spend_rentals(token) ON DELETE RESTRICT
) STRICT;

CREATE TABLE IF NOT EXISTS compute_spend_credit_reservations (
  token TEXT NOT NULL REFERENCES compute_spend_rentals(token) ON DELETE RESTRICT,
  grant_id TEXT NOT NULL REFERENCES compute_spend_credits(grant_id) ON DELETE RESTRICT,
  amount_micro INTEGER NOT NULL CHECK(amount_micro>0),
  created_ms INTEGER NOT NULL,
  released_ms INTEGER,
  PRIMARY KEY(token,grant_id)
) STRICT;

CREATE TABLE IF NOT EXISTS compute_fake_resources (
  token TEXT PRIMARY KEY REFERENCES compute_spend_rentals(token) ON DELETE RESTRICT,
  resource_id TEXT NOT NULL UNIQUE,
  offer TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('active','stopped')),
  deadline_ms INTEGER NOT NULL,
  created_ms INTEGER NOT NULL,
  changed_ms INTEGER NOT NULL DEFAULT 0
) STRICT;

-- User-reported, local-only obligations for manually managed Google VMs.
-- These fields are not provider observations and never control cloud resources.
CREATE TABLE IF NOT EXISTS compute_spend_manual_google (
  alias TEXT PRIMARY KEY CHECK(length(alias) BETWEEN 1 AND 32),
  revision INTEGER NOT NULL CHECK(revision > 0),
  cutoff_ms INTEGER NOT NULL CHECK(cutoff_ms >= 0),
  vm_state TEXT NOT NULL CHECK(vm_state IN ('running','stopped','unknown')),
  disks_state TEXT NOT NULL CHECK(disks_state IN ('active','retained','none','unknown')),
  ip_state TEXT NOT NULL CHECK(ip_state IN ('reserved','released','unknown')),
  billing_state TEXT NOT NULL CHECK(billing_state IN ('open','checked','unknown')),
  reviewed_ms INTEGER,
  closed INTEGER NOT NULL CHECK(closed IN (0,1)),
  changed_ms INTEGER NOT NULL CHECK(changed_ms >= 0)
) STRICT;

-- Explicit human confirmation binds one reviewed obligation revision to one
-- registered endpoint and pin. Historical rows remain; a later review or
-- machine re-registration needs a new, distinct confirmation.
CREATE TABLE IF NOT EXISTS compute_spend_manual_google_links (
  alias TEXT NOT NULL REFERENCES compute_spend_manual_google(alias) ON DELETE RESTRICT,
  manual_revision INTEGER NOT NULL CHECK(manual_revision > 0),
  machine_id TEXT NOT NULL,
  machine_revision INTEGER NOT NULL CHECK(machine_revision > 0),
  host TEXT NOT NULL,
  username TEXT NOT NULL,
  port INTEGER NOT NULL CHECK(port BETWEEN 1 AND 65535),
  fingerprint TEXT NOT NULL,
  cutoff_ms INTEGER NOT NULL CHECK(cutoff_ms >= 0),
  confirmation_sha TEXT NOT NULL CHECK(length(confirmation_sha)=64),
  created_ms INTEGER NOT NULL CHECK(created_ms >= 0),
  PRIMARY KEY(alias,manual_revision,machine_id,machine_revision)
) STRICT;
