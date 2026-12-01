"""Command-line interface for the imauth Python SDK.

Thin wrapper over :class:`imauth.ImauthClient` so the gRPC surface is reachable
from a shell — and, since the package ships a console script, runnable with
``uvx``::

    uvx --from <wheel-url> imauth --server localhost:6100 login --platform naver

Connection defaults come from the environment so they don't have to be repeated:
``IMAUTH_URL`` (default ``localhost:6100``) and ``IMAUTH_API_KEY``.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path
from typing import TYPE_CHECKING, cast

from imauth.client import ImauthClient
from imauth.exceptions import ImauthError
from imauth.models import FetchEvent, FetchStatus, Platform

if TYPE_CHECKING:
    from collections.abc import Callable, Iterable


def _emit(obj) -> None:
    if hasattr(obj, "model_dump"):
        obj = obj.model_dump()
    print(json.dumps(obj, ensure_ascii=False, default=str))


def _client(args: argparse.Namespace) -> ImauthClient:
    root_certificates = (
        Path(args.tls_ca_cert).read_bytes() if args.tls_ca_cert is not None else None
    )
    return ImauthClient(
        server_address=args.server,
        api_key=args.api_key,
        root_certificates=root_certificates,
        server_name=args.tls_server_name,
    )


def _cmd_login(client: ImauthClient, args: argparse.Namespace) -> int:
    for event in client.login(Platform(args.platform)):
        _emit(event)
    return 0


def _cmd_status(client: ImauthClient, args: argparse.Namespace) -> int:
    event = client.get_status(args.session_id)
    if event is None:
        print(f"session not found: {args.session_id}", file=sys.stderr)
        return 1
    _emit(event)
    return 0


def _cmd_cancel(client: ImauthClient, args: argparse.Namespace) -> int:
    client.cancel(args.session_id)
    return 0


def _cmd_cookies(client: ImauthClient, args: argparse.Namespace) -> int:
    cookies = client.get_cookies(Platform(args.platform), domains=args.domain or None)
    _emit([c.model_dump() for c in cookies])
    return 0


def _cmd_validate(client: ImauthClient, args: argparse.Namespace) -> int:
    validation = client.validate_session_details(Platform(args.platform))
    _emit({"platform": args.platform, **validation.model_dump()})
    return 0 if validation.valid else 1


def _cmd_connections(client: ImauthClient, _args: argparse.Namespace) -> int:
    _emit(client.get_connection_status())
    return 0


def _cmd_export(client: ImauthClient, args: argparse.Namespace) -> int:
    print(client.export_netscape(Platform(args.platform)), end="")
    return 0


def _completed(events: Iterable[FetchEvent]) -> FetchEvent | None:
    """Return the COMPLETED event, telling stderr about viewer challenges."""
    for event in events:
        if event.status == FetchStatus.COMPLETED:
            return event
        if event.status == FetchStatus.CHALLENGE_REQUIRED:
            print(f"{event.message}: {event.viewer_url}", file=sys.stderr)
    print("error: the fetch ended without a result", file=sys.stderr)
    return None


def _cmd_fetch_page(client: ImauthClient, args: argparse.Namespace) -> int:
    platform = Platform(cast("str", args.platform))
    page = _completed(client.fetch_page(platform, cast("str", args.url)))
    if page is None:
        return 1
    out = cast("str | None", args.out)
    if out:
        _ = Path(out).write_text(page.html, encoding="utf-8")
        _emit(page.model_dump(exclude={"html", "content"}))
    else:
        print(page.html)
    return 0


def _cmd_fetch_attachment(client: ImauthClient, args: argparse.Namespace) -> int:
    events = client.fetch_attachment(
        Platform(cast("str", args.platform)),
        cast("str", args.url),
        referer_url=cast("str | None", args.referer),
    )
    file = _completed(events)
    if file is None:
        return 1
    path = Path(cast("str", args.out_dir)) / Path(file.file_name).name
    _ = path.write_bytes(file.content)
    summary = file.model_dump(exclude={"html", "content"})
    _emit({**summary, "path": str(path), "size": len(file.content)})
    return 0


def _cmd_creds_save(client: ImauthClient, args: argparse.Namespace) -> int:
    password = args.password or os.environ.get("IMAUTH_CRED_PASSWORD", "")
    client.save_credentials(
        Platform(args.platform), args.username, password, twofa_method=args.twofa
    )
    return 0


def _cmd_creds_get(client: ImauthClient, args: argparse.Namespace) -> int:
    info = client.get_credentials(Platform(args.platform))
    if info is None:
        print(f"no credentials for {args.platform}", file=sys.stderr)
        return 1
    _emit(info)
    return 0


def _cmd_creds_delete(client: ImauthClient, args: argparse.Namespace) -> int:
    existed = client.delete_credentials(Platform(args.platform))
    _emit({"platform": args.platform, "deleted": existed})
    return 0


def _add_fetch_commands(
    add_parser: Callable[..., argparse.ArgumentParser],
    platform_arg: Callable[[argparse.ArgumentParser], None],
) -> None:
    p = add_parser("fetch-page", help="open a page in the signed-in imauth browser")
    platform_arg(p)
    _ = p.add_argument("--url", required=True)
    _ = p.add_argument("--out", help="write the HTML here instead of stdout")
    p.set_defaults(func=_cmd_fetch_page)

    p = add_parser(
        "fetch-attachment", help="download an attachment through the imauth browser"
    )
    platform_arg(p)
    _ = p.add_argument("--url", required=True)
    _ = p.add_argument("--referer", help="page that links to the attachment")
    _ = p.add_argument("--out-dir", default=".", help="directory for the file")
    p.set_defaults(func=_cmd_fetch_attachment)


def _build_parser() -> argparse.ArgumentParser:
    platforms = [p.value for p in Platform]
    parser = argparse.ArgumentParser(prog="imauth", description="imauth gRPC client")
    parser.add_argument(
        "--server",
        default=os.environ.get("IMAUTH_URL", "localhost:6100"),
        help="gRPC server address (env IMAUTH_URL, default localhost:6100)",
    )
    parser.add_argument(
        "--api-key",
        default=os.environ.get("IMAUTH_API_KEY"),
        help="bearer API key (env IMAUTH_API_KEY)",
    )
    parser.add_argument(
        "--tls-ca-cert",
        default=os.environ.get("IMAUTH_TLS_CA_CERT"),
        help="CA certificate file for TLS (env IMAUTH_TLS_CA_CERT)",
    )
    parser.add_argument(
        "--tls-server-name",
        default=os.environ.get("IMAUTH_TLS_SERVER_NAME"),
        help="TLS server name override (env IMAUTH_TLS_SERVER_NAME)",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    def _platform_arg(p: argparse.ArgumentParser) -> None:
        p.add_argument("--platform", required=True, choices=platforms)

    p = sub.add_parser("login", help="start a user-driven login and stream events")
    _platform_arg(p)
    p.set_defaults(func=_cmd_login)

    p = sub.add_parser("status", help="get current status of a session")
    p.add_argument("--session-id", required=True)
    p.set_defaults(func=_cmd_status)

    p = sub.add_parser("cancel", help="cancel an in-flight session")
    p.add_argument("--session-id", required=True)
    p.set_defaults(func=_cmd_cancel)

    p = sub.add_parser("cookies", help="list stored cookies for a platform")
    _platform_arg(p)
    p.add_argument("--domain", action="append", help="filter by domain (repeatable)")
    p.set_defaults(func=_cmd_cookies)

    p = sub.add_parser(
        "validate",
        help="check whether a platform session is signed in (asks the provider)",
    )
    _platform_arg(p)
    p.set_defaults(func=_cmd_validate)

    p = sub.add_parser("connections", help="connection status for all platforms")
    p.set_defaults(func=_cmd_connections)

    p = sub.add_parser("export-netscape", help="export cookies in Netscape format")
    _platform_arg(p)
    p.set_defaults(func=_cmd_export)

    _add_fetch_commands(sub.add_parser, _platform_arg)

    p = sub.add_parser("creds-save", help="save credentials for a platform")
    _platform_arg(p)
    p.add_argument("--username", required=True)
    p.add_argument(
        "--password",
        help="password (or set IMAUTH_CRED_PASSWORD to avoid leaking it to argv)",
    )
    p.add_argument("--twofa", default=None, help="2FA method")
    p.set_defaults(func=_cmd_creds_save)

    p = sub.add_parser("creds-get", help="show stored credential info for a platform")
    _platform_arg(p)
    p.set_defaults(func=_cmd_creds_get)

    p = sub.add_parser("creds-delete", help="delete stored credentials for a platform")
    _platform_arg(p)
    p.set_defaults(func=_cmd_creds_delete)

    return parser


def main(argv: list[str] | None = None) -> int:
    args = _build_parser().parse_args(argv)
    client = _client(args)
    try:
        return args.func(client, args)
    except ImauthError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130
    finally:
        client.close()


if __name__ == "__main__":
    raise SystemExit(main())
