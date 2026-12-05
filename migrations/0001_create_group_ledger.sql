CREATE TYPE app_role AS ENUM ('admin', 'user');

-- Account provisioning assigns the ID. Ledger participants can exist without a login.
CREATE TABLE app_account (
    id UUID PRIMARY KEY,
    role app_role NOT NULL DEFAULT 'user',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE expense_group (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL CHECK (btrim(name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    archived_at TIMESTAMPTZ
);

CREATE TABLE currency (
    code TEXT PRIMARY KEY CHECK (code ~ '^[A-Z]{3}$')
);

INSERT INTO currency (code) VALUES ('CAD'), ('USD'), ('MXN'), ('PEN'), ('CLP'), ('BRL'), ('IDR');

CREATE TABLE participant (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id UUID NOT NULL REFERENCES expense_group (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (btrim(name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (group_id, id)
);

CREATE TABLE purchase (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id UUID NOT NULL REFERENCES expense_group (id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (btrim(name) <> ''),
    date DATE NOT NULL,
    currency TEXT NOT NULL REFERENCES currency (code),
    paid_by UUID NOT NULL,
    store TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (group_id, id),
    FOREIGN KEY (group_id, paid_by) REFERENCES participant (group_id, id) ON DELETE RESTRICT
);

CREATE TABLE purchase_detail (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id UUID NOT NULL,
    purchase_id UUID NOT NULL,
    item_name TEXT NOT NULL CHECK (btrim(item_name) <> ''),
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    price NUMERIC(20, 8) NOT NULL CHECK (price >= 0 AND price <> 'NaN'::numeric),
    tax_rate NUMERIC(20, 8) NOT NULL DEFAULT 0 CHECK (tax_rate BETWEEN 0 AND 100),
    total_price NUMERIC GENERATED ALWAYS AS (quantity * price * (1 + tax_rate / 100)) STORED,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (group_id, id),
    FOREIGN KEY (group_id, purchase_id) REFERENCES purchase (group_id, id) ON DELETE CASCADE
);

CREATE TABLE purchase_detail_share (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id UUID NOT NULL,
    purchase_detail_id UUID NOT NULL,
    participant_id UUID NOT NULL,
    share_rate NUMERIC(20, 8) NOT NULL CHECK (share_rate BETWEEN 0 AND 1),
    UNIQUE (group_id, purchase_detail_id, participant_id),
    FOREIGN KEY (group_id, purchase_detail_id) REFERENCES purchase_detail (group_id, id) ON DELETE CASCADE,
    FOREIGN KEY (group_id, participant_id) REFERENCES participant (group_id, id) ON DELETE RESTRICT
);

CREATE TABLE payment (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id UUID NOT NULL REFERENCES expense_group (id) ON DELETE RESTRICT,
    from_participant_id UUID NOT NULL,
    to_participant_id UUID NOT NULL,
    amount NUMERIC(20, 8) NOT NULL CHECK (amount > 0 AND amount <> 'NaN'::numeric),
    currency TEXT NOT NULL REFERENCES currency (code),
    date DATE NOT NULL,
    notes TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (from_participant_id <> to_participant_id),
    FOREIGN KEY (group_id, from_participant_id) REFERENCES participant (group_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (group_id, to_participant_id) REFERENCES participant (group_id, id) ON DELETE RESTRICT
);

CREATE INDEX purchase_group_date_idx ON purchase (group_id, date DESC, id);
CREATE INDEX purchase_group_payer_idx ON purchase (group_id, paid_by);
CREATE INDEX purchase_detail_group_purchase_idx ON purchase_detail (group_id, purchase_id);
CREATE INDEX purchase_detail_share_group_participant_idx ON purchase_detail_share (group_id, participant_id);
CREATE INDEX payment_group_date_idx ON payment (group_id, date DESC, id);
CREATE INDEX payment_group_sender_idx ON payment (group_id, from_participant_id);
CREATE INDEX payment_group_recipient_idx ON payment (group_id, to_participant_id);

CREATE VIEW purchase_total AS
SELECT p.group_id, p.id AS purchase_id, round(coalesce(sum(d.total_price), 0), 8) AS total_amount
FROM purchase p
LEFT JOIN purchase_detail d ON d.group_id = p.group_id AND d.purchase_id = p.id
GROUP BY p.group_id, p.id;

CREATE VIEW participant_balance AS
SELECT group_id, participant_id, currency, round(sum(delta), 8) AS balance
FROM (
    SELECT p.group_id, p.paid_by AS participant_id, p.currency, t.total_amount AS delta
    FROM purchase p
    JOIN purchase_total t ON t.group_id = p.group_id AND t.purchase_id = p.id

    UNION ALL

    SELECT s.group_id, s.participant_id, p.currency, -(d.total_price * s.share_rate)
    FROM purchase_detail_share s
    JOIN purchase_detail d ON d.group_id = s.group_id AND d.id = s.purchase_detail_id
    JOIN purchase p ON p.group_id = d.group_id AND p.id = d.purchase_id

    UNION ALL

    SELECT group_id, from_participant_id, currency, amount FROM payment

    UNION ALL

    SELECT group_id, to_participant_id, currency, -amount FROM payment
) AS entries
GROUP BY group_id, participant_id, currency;

CREATE FUNCTION check_ledger_group_writable() RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
DECLARE
    ledger_group_id UUID;
    group_archived_at TIMESTAMPTZ;
BEGIN
    IF TG_OP = 'UPDATE' AND OLD.group_id <> NEW.group_id THEN
        RAISE EXCEPTION 'Ledger records cannot move between groups' USING ERRCODE = '23514';
    END IF;

    IF TG_OP = 'DELETE' THEN
        ledger_group_id := OLD.group_id;
    ELSE
        ledger_group_id := NEW.group_id;
    END IF;

    -- Writes can share this lock. Updating archived_at must wait for them to finish.
    SELECT archived_at INTO group_archived_at
    FROM expense_group WHERE id = ledger_group_id FOR SHARE;

    IF group_archived_at IS NOT NULL THEN
        RAISE EXCEPTION 'Archived expense groups are read-only' USING ERRCODE = '23514';
    END IF;

    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER participant_writable BEFORE INSERT OR UPDATE OR DELETE ON participant
FOR EACH ROW EXECUTE FUNCTION check_ledger_group_writable();

CREATE TRIGGER purchase_writable BEFORE INSERT OR UPDATE OR DELETE ON purchase
FOR EACH ROW EXECUTE FUNCTION check_ledger_group_writable();

CREATE TRIGGER purchase_detail_writable BEFORE INSERT OR UPDATE OR DELETE ON purchase_detail
FOR EACH ROW EXECUTE FUNCTION check_ledger_group_writable();

CREATE TRIGGER purchase_detail_share_writable BEFORE INSERT OR UPDATE OR DELETE ON purchase_detail_share
FOR EACH ROW EXECUTE FUNCTION check_ledger_group_writable();

CREATE TRIGGER payment_writable BEFORE INSERT OR UPDATE OR DELETE ON payment
FOR EACH ROW EXECUTE FUNCTION check_ledger_group_writable();
