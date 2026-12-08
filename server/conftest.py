import pytest

import lookalike


@pytest.fixture(autouse=True)
def no_lookalike_model_calls(monkeypatch):
    """Tests never reach a real cleanup model; the judge then keeps every word."""
    monkeypatch.setattr(lookalike, "probability", lambda url, model, prompt: None)
