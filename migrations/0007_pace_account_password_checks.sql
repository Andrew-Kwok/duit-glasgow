ALTER TABLE auth.login_attempt
    ADD COLUMN next_check_at TIMESTAMPTZ;
