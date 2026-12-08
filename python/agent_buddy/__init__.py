"""Compatibility import for 0.2 clients. New code should import agent_body."""
from agent_body import *  # noqa: F401,F403
from agent_body import __all__ as __all__, _BaseTransport as _BaseTransport
