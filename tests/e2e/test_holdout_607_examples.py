"""Holdout tests of #616 and #618."""

from __future__ import annotations

from test_acceptance_607_examples import parse_hana_url


def test_user_and_password_decode_like_a_url_not_a_form() -> None:
    parsed = parse_hana_url("hdbsqls://us%40er:a+b%2Fc@h:39017")
    assert (parsed["user"], parsed["password"]) == ("us@er", "a+b/c")


def test_insecure_url_switches_validation_off() -> None:
    parsed = parse_hana_url("hdbsqls://u:p@h:39017?insecure_omit_server_certificate_check")
    assert parsed["encrypt"] is True
    assert parsed["sslValidateCertificate"] is False
