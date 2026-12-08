"""Compatibility import; the singleton, transports and event types are not duplicated."""
from agent_body.client import *  # noqa: F401,F403
from agent_body.client import __all__ as __all__, _BaseTransport as _BaseTransport
