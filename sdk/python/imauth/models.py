"""Pydantic models for imauth types."""

from enum import Enum

from pydantic import BaseModel, Field


class Platform(str, Enum):
    INSTAGRAM = "instagram"
    THREADS = "threads"
    NAVER = "naver"
    NOVELPIA = "novelpia"
    MUNPIA = "munpia"


class AuthStatus(str, Enum):
    IDLE = "idle"
    LOADING = "loading"
    AUTHENTICATING = "authenticating"
    WAITING_FOR_USER = "waiting_for_user"
    CONNECTED = "connected"
    FAILED = "failed"


class Cookie(BaseModel):
    name: str
    value: str
    domain: str
    path: str = "/"
    expires: int = 0
    http_only: bool = False
    secure: bool = False


class AuthEvent(BaseModel):
    status: AuthStatus
    session_id: str = ""
    message: str = ""
    requires_input: bool = False
    input_type: str = ""
    cookies: list[Cookie] = Field(default_factory=list)
    viewer_url: str = ""


class CredentialInfo(BaseModel):
    platform: Platform
    username: str
    has_password: bool
    twofa_method: str = ""


class SessionValidation(BaseModel):
    valid: bool
    expires_at: int
    session_cookie_name: str
    # True when the provider itself confirmed ``valid``; False when it could
    # not be asked and ``valid`` only reflects the stored session cookie.
    verified: bool = False
