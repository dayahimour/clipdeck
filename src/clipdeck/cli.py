"""Command-line interface and single-instance launcher for ClipDeck."""

from __future__ import annotations

import argparse
import sys

from clipdeck import __app_name__, __version__


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="clipdeck",
        description="ClipDeck — Modern, keyboard-first open-source clipboard manager for Linux.",
    )
    parser.add_argument(
        "--toggle",
        action="store_true",
        help="Toggle the floating clipboard card (starts daemon if not running).",
    )
    parser.add_argument(
        "--background",
        action="store_true",
        help="Start silently in the system tray without opening the card immediately.",
    )
    parser.add_argument(
        "--pause",
        action="store_true",
        help="Pause or resume clipboard recording on a running instance.",
    )
    parser.add_argument(
        "--settings",
        action="store_true",
        help="Open the Settings & Shortcuts dialog.",
    )
    parser.add_argument(
        "--status",
        action="store_true",
        help="Print running status and exit.",
    )
    parser.add_argument(
        "--quit",
        action="store_true",
        help="Gracefully stop a running ClipDeck instance.",
    )
    parser.add_argument(
        "--version",
        action="version",
        version=f"{__app_name__} {__version__}",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)

    # Import Qt IPC lazily so --help / --version run instantaneously
    from clipdeck.ipc import send_ipc_command

    if args.status:
        ok, reply = send_ipc_command("status")
        if ok:
            print(reply)
            return 0
        print("ClipDeck is not running.")
        return 1

    if args.quit:
        ok, _ = send_ipc_command("quit")
        if ok:
            print("ClipDeck stopped.")
            return 0
        print("ClipDeck is not running.")
        return 0

    if args.pause:
        ok, _ = send_ipc_command("pause")
        if ok:
            return 0
        print("ClipDeck is not running. Start it with: clipdeck --background", file=sys.stderr)
        return 1

    if args.settings:
        ok, _ = send_ipc_command("settings")
        if ok:
            return 0
        from clipdeck.app import run_app

        return run_app(show_on_start=False, open_settings=True)

    if args.toggle:
        ok, _ = send_ipc_command("toggle")
        if ok:
            return 0
        # Not yet running: start daemon and open the card right away
        from clipdeck.app import run_app

        return run_app(show_on_start=True)

    # Default invocation (`clipdeck` or `clipdeck --background`):
    ok, _ = send_ipc_command("ping" if args.background else "toggle")
    if ok:
        return 0

    from clipdeck.app import run_app

    return run_app(show_on_start=not args.background)


if __name__ == "__main__":
    raise SystemExit(main())
