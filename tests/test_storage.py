"""Tests for ClipStorage SQLite persistence, deduplication, pinning, images, and pruning."""

from __future__ import annotations

from pathlib import Path

from clipdeck.storage import ClipStorage, classify_text, make_text_preview


def _make_storage(tmp_path: Path) -> ClipStorage:
    return ClipStorage(
        db_path=tmp_path / "history.db",
        img_dir=tmp_path / "images",
        thumb_dir=tmp_path / "thumbs",
    )


def test_classify_text_subtypes():
    assert classify_text("https://github.com/clipdeck") == "url"
    assert classify_text("#4F8CFF") == "color"
    assert classify_text("#fff") == "color"
    assert classify_text("hello@example.com") == "email"
    assert classify_text("def greet(name):\n    return f'Hi {name}'") == "code"
    assert classify_text("مرحباً بالعالم") == "text"


def test_text_insert_dedup_and_order(tmp_path: Path):
    st = _make_storage(tmp_path)
    try:
        assert st.add_text("   \n\t  ") is None

        a = st.add_text("First item", now=100.0)
        b = st.add_text("Second item", now=200.0)
        assert a is not None and b is not None
        assert [i.id for i in st.list_items()] == [b.id, a.id]

        # Re-copying "First item" deduplicates and bumps it back to top
        a_again = st.add_text("First item", now=300.0)
        assert a_again is not None
        assert a_again.id == a.id
        assert a_again.copy_count == 2
        # Re-copying from ClipDeck itself (touch_item with reorder=False) must NOT change list order
        b_touched = st.touch_item(b.id, reorder=False)
        assert b_touched is not None and b_touched.copy_count == 2
        assert [i.id for i in st.list_items()] == [a.id, b.id]
    finally:
        st.close()


def test_pinning_anchors_multiple_items_at_top_and_protects_from_pruning(tmp_path: Path):
    st = _make_storage(tmp_path)
    try:
        c1 = st.add_text("Pinned one", now=10.0)
        c2 = st.add_text("Normal one", now=20.0)
        c3 = st.add_text("Pinned two", now=30.0)
        c4 = st.add_text("Newest normal", now=40.0)
        assert c1 and c2 and c3 and c4

        st.toggle_pin(c1.id, now=100.0)
        st.toggle_pin(c3.id, now=200.0)

        ordered = st.list_items()
        assert [i.id for i in ordered] == [c3.id, c1.id, c4.id, c2.id]
        assert [i.id for i in st.list_items(kind_filter="pinned")] == [c3.id, c1.id]

        # Prune unpinned to 1: pinned items MUST stay intact
        removed = st.prune(1)
        assert removed == 1
        assert [i.id for i in st.list_items()] == [c3.id, c1.id, c4.id]

        # Clear unpinned leaves only pinned items
        cleared = st.clear_unpinned()
        assert cleared == 1
        assert [i.id for i in st.list_items()] == [c3.id, c1.id]
    finally:
        st.close()


def test_image_storage_dedup_and_file_cleanup(tmp_path: Path):
    st = _make_storage(tmp_path)
    try:
        fake_png = b"\x89PNG\r\n\x1a\nFAKEIMAGEBYTES12345"
        fake_thumb = b"\x89PNG\r\n\x1a\nTHUMB"

        img = st.add_image(fake_png, width=800, height=600, thumb_bytes=fake_thumb, now=50.0)
        assert img is not None
        assert img.kind == "image"
        assert img.image_width == 800 and img.image_height == 600

        img_file = st.resolve_image_path(img)
        thumb_file = st.resolve_thumb_path(img)
        assert img_file is not None and img_file.exists()
        assert thumb_file is not None and thumb_file.exists()

        # Duplicate image bumps without creating a new row
        img2 = st.add_image(fake_png, width=800, height=600, thumb_bytes=fake_thumb, now=60.0)
        assert img2 is not None and img2.id == img.id and img2.copy_count == 2

        # Filter by image vs text
        st.add_text("Hello world", now=70.0)
        assert len(st.list_items(kind_filter="image")) == 1
        assert len(st.list_items(kind_filter="text")) == 1

        # Deleting image removes files on disk too
        assert st.delete_item(img.id) is True
        assert not img_file.exists()
        assert not thumb_file.exists()
    finally:
        st.close()


def test_search_and_preview_generation(tmp_path: Path):
    st = _make_storage(tmp_path)
    try:
        st.add_text("مرحباً بك في مدير الحافظة ClipDeck", now=10.0)
        st.add_text("SELECT * FROM users WHERE active = 1;", now=20.0)

        ar_hits = st.list_items(search="الحافظة")
        assert len(ar_hits) == 1
        sql_hits = st.list_items(search="SELECT")
        assert len(sql_hits) == 1

        preview = make_text_preview("\n\n   \nLine 1\nLine 2\nLine 3\nLine 4\nLine 5\n", max_lines=3)
        assert preview.startswith("Line 1")
        assert preview.endswith("…")
    finally:
        st.close()


def test_search_treats_wildcards_literally(tmp_path):
    from clipdeck.storage import ClipStorage

    st = ClipStorage(tmp_path / "w.db", tmp_path / "i", tmp_path / "t")
    try:
        st.add_text("discount 50% today", now=1.0)
        st.add_text("discount 500 today", now=2.0)
        st.add_text("snake_case_name", now=3.0)
        st.add_text("snakeXcaseYname", now=4.0)
        assert [i.text_content for i in st.list_items(search="50%")] == ["discount 50% today"]
        assert [i.text_content for i in st.list_items(search="snake_case")] == ["snake_case_name"]
        assert len(st.list_items(search="url")) == 0  # subtype names only match exactly
    finally:
        st.close()


def test_list_items_exclude_and_paginate(tmp_path):
    from clipdeck.storage import ClipStorage

    st = ClipStorage(tmp_path / "p.db", tmp_path / "i", tmp_path / "t")
    try:
        ids = [st.add_text(f"item {i}", now=float(i)).id for i in range(10)]
        assert ids[9] not in [i.id for i in st.list_items(exclude_ids=[ids[9]])]
        assert len(st.list_items(limit=3, offset=8)) == 2
    finally:
        st.close()


def test_search_treats_wildcards_literally(tmp_path):
    from clipdeck.storage import ClipStorage

    st = ClipStorage(tmp_path / "w.db", tmp_path / "i", tmp_path / "t")
    try:
        st.add_text("discount 50% today", now=1.0)
        st.add_text("discount 500 today", now=2.0)
        st.add_text("snake_case_name", now=3.0)
        st.add_text("snakeXcaseYname", now=4.0)
        assert [i.text_content for i in st.list_items(search="50%")] == ["discount 50% today"]
        assert [i.text_content for i in st.list_items(search="snake_case")] == ["snake_case_name"]
    finally:
        st.close()


def test_list_items_exclude_and_paginate(tmp_path):
    from clipdeck.storage import ClipStorage

    st = ClipStorage(tmp_path / "p.db", tmp_path / "i", tmp_path / "t")
    try:
        ids = [st.add_text(f"item {i}", now=float(i)).id for i in range(10)]
        assert ids[9] not in [i.id for i in st.list_items(exclude_ids=[ids[9]])]
        assert len(st.list_items(limit=3, offset=8)) == 2
    finally:
        st.close()
