from imauth.v1 import common_pb2 as _common_pb2
from google.protobuf.internal import enum_type_wrapper as _enum_type_wrapper
from google.protobuf import descriptor as _descriptor
from google.protobuf import message as _message
from typing import ClassVar as _ClassVar, Optional as _Optional, Union as _Union

DESCRIPTOR: _descriptor.FileDescriptor

class FetchStatus(int, metaclass=_enum_type_wrapper.EnumTypeWrapper):
    __slots__ = ()
    FETCH_STATUS_UNSPECIFIED: _ClassVar[FetchStatus]
    FETCH_STATUS_LOADING: _ClassVar[FetchStatus]
    FETCH_STATUS_CHALLENGE_REQUIRED: _ClassVar[FetchStatus]
    FETCH_STATUS_COMPLETED: _ClassVar[FetchStatus]
FETCH_STATUS_UNSPECIFIED: FetchStatus
FETCH_STATUS_LOADING: FetchStatus
FETCH_STATUS_CHALLENGE_REQUIRED: FetchStatus
FETCH_STATUS_COMPLETED: FetchStatus

class FetchPageRequest(_message.Message):
    __slots__ = ("platform", "url")
    PLATFORM_FIELD_NUMBER: _ClassVar[int]
    URL_FIELD_NUMBER: _ClassVar[int]
    platform: _common_pb2.Platform
    url: str
    def __init__(self, platform: _Optional[_Union[_common_pb2.Platform, str]] = ..., url: _Optional[str] = ...) -> None: ...

class FetchAttachmentRequest(_message.Message):
    __slots__ = ("platform", "url", "referer_url")
    PLATFORM_FIELD_NUMBER: _ClassVar[int]
    URL_FIELD_NUMBER: _ClassVar[int]
    REFERER_URL_FIELD_NUMBER: _ClassVar[int]
    platform: _common_pb2.Platform
    url: str
    referer_url: str
    def __init__(self, platform: _Optional[_Union[_common_pb2.Platform, str]] = ..., url: _Optional[str] = ..., referer_url: _Optional[str] = ...) -> None: ...

class FetchPageResponse(_message.Message):
    __slots__ = ("status", "message", "viewer_url", "final_url", "http_status", "title", "html")
    STATUS_FIELD_NUMBER: _ClassVar[int]
    MESSAGE_FIELD_NUMBER: _ClassVar[int]
    VIEWER_URL_FIELD_NUMBER: _ClassVar[int]
    FINAL_URL_FIELD_NUMBER: _ClassVar[int]
    HTTP_STATUS_FIELD_NUMBER: _ClassVar[int]
    TITLE_FIELD_NUMBER: _ClassVar[int]
    HTML_FIELD_NUMBER: _ClassVar[int]
    status: FetchStatus
    message: str
    viewer_url: str
    final_url: str
    http_status: int
    title: str
    html: str
    def __init__(self, status: _Optional[_Union[FetchStatus, str]] = ..., message: _Optional[str] = ..., viewer_url: _Optional[str] = ..., final_url: _Optional[str] = ..., http_status: _Optional[int] = ..., title: _Optional[str] = ..., html: _Optional[str] = ...) -> None: ...

class FetchAttachmentResponse(_message.Message):
    __slots__ = ("status", "message", "viewer_url", "final_url", "http_status", "content_type", "file_name", "content")
    STATUS_FIELD_NUMBER: _ClassVar[int]
    MESSAGE_FIELD_NUMBER: _ClassVar[int]
    VIEWER_URL_FIELD_NUMBER: _ClassVar[int]
    FINAL_URL_FIELD_NUMBER: _ClassVar[int]
    HTTP_STATUS_FIELD_NUMBER: _ClassVar[int]
    CONTENT_TYPE_FIELD_NUMBER: _ClassVar[int]
    FILE_NAME_FIELD_NUMBER: _ClassVar[int]
    CONTENT_FIELD_NUMBER: _ClassVar[int]
    status: FetchStatus
    message: str
    viewer_url: str
    final_url: str
    http_status: int
    content_type: str
    file_name: str
    content: bytes
    def __init__(self, status: _Optional[_Union[FetchStatus, str]] = ..., message: _Optional[str] = ..., viewer_url: _Optional[str] = ..., final_url: _Optional[str] = ..., http_status: _Optional[int] = ..., content_type: _Optional[str] = ..., file_name: _Optional[str] = ..., content: _Optional[bytes] = ...) -> None: ...
