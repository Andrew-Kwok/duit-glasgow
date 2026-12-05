ALTER TABLE payment
    ADD COLUMN sent_amount NUMERIC(20, 8),
    ADD COLUMN sent_currency TEXT REFERENCES currency (code),
    ADD CONSTRAINT payment_sent_pair CHECK (
        (sent_amount IS NULL AND sent_currency IS NULL)
        OR (
            sent_amount IS NOT NULL AND sent_amount > 0 AND sent_amount <> 'NaN'::numeric
            AND sent_currency IS NOT NULL AND sent_currency <> currency
        )
    );

INSERT INTO currency (code) VALUES ('SGD'), ('GBP');
