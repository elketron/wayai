# /// script
# dependencies = ["playwright==1.56.0"]
# ///
"""Browser companion to the isolated browser_viewer_controls Rust test."""
import os
import shutil
import sys

from playwright.sync_api import expect, sync_playwright


def check_viewer(page):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(f"{sys.argv[1]}?token={os.environ.pop('WAYAI_TEST_TOKEN')}")
    assert page.url == sys.argv[1]
    page.wait_for_function("document.querySelector('#screen').naturalWidth === 420")
    # A new stream may start below the previous server's last frame number.
    page.evaluate("() => { shownSeq = Number.MAX_SAFE_INTEGER; socket.close(); }")
    page.wait_for_function("shownSeq > 0 && shownSeq < Number.MAX_SAFE_INTEGER")
    expect(page.locator("#autoFit")).to_have_attribute("aria-pressed", "false")
    expect(page.locator("#textToggle")).to_have_attribute("aria-pressed", "false")
    page.locator('[data-tool="laser"]').click()
    overlay = page.locator("#overlay")
    overlay.click()
    assert overlay.evaluate("""c => c.getContext("2d").getImageData(210,420,1,1).data[3] > 0""")
    page.locator('[data-tool="pen"]').click()
    overlay.click()
    expect(page.locator("#send")).to_be_enabled()
    page.evaluate("socket.close()")
    page.wait_for_function("frozenSeq !== null && shownSeq === 0 && latest !== null")
    overlay.click()
    expect(page.locator("#send")).to_contain_text("(2)")
    page.once("dialog", lambda dialog: dialog.dismiss())
    page.select_option("#sessionSelect", "desktop")
    expect(page.locator("#sessionSelect")).to_have_value("phone")
    page.locator("#send").click()
    expect(page.locator("#notes")).to_be_visible()
    page.locator("#lockSize").click()
    expect(page.locator("#fit")).to_be_disabled()
    page.locator("#drive").click()
    expect(page.locator("#drive")).to_have_attribute("aria-pressed", "true")
    other = page.context.new_page()
    other.goto(sys.argv[1])
    other.wait_for_function("document.querySelector('#screen').naturalWidth === 420")
    expect(other.locator("#fit")).to_be_disabled()
    other.locator("#drive").click()
    expect(other.locator("#status")).to_contain_text("Drive unavailable")
    expect(other.locator("#drive")).to_have_attribute("aria-pressed", "false")
    other.close()
    page.keyboard.press("Shift+Escape")
    expect(page.locator("#drive")).to_have_attribute("aria-pressed", "false")
    page.set_viewport_size({"width": 390, "height": 844})
    expect(page.locator("#toolsMenu")).to_be_visible()
    assert page.locator("header").bounding_box()["height"] < 160
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    if path := os.environ.get("WAYAI_BROWSER_SCREENSHOT"):
        page.screenshot(path=path)
    assert page.locator("#screen").evaluate("img => img.naturalHeight") == 840
    page.set_viewport_size({"width": 1280, "height": 800})
    page.select_option("#sessionSelect", "desktop")
    page.wait_for_function("document.querySelector('#screen').naturalWidth === 320")
    expect(page.locator("#notes")).to_be_hidden()
    expect(page.locator("#fit")).to_be_enabled()
    page.select_option("#sessionSelect", "phone")
    page.wait_for_function("document.querySelector('#screen').naturalWidth === 420")
    expect(page.locator("#notes")).to_be_visible()
    expect(page.locator("#fit")).to_be_disabled()
    page.locator("#lockSize").click()
    page.locator("#fit").click()
    page.wait_for_function("document.querySelector('#screen').naturalHeight !== 840")
    assert page.locator("#screen").evaluate("img => img.naturalHeight > img.naturalWidth")
    page.locator("#autoFit").click()
    expect(page.locator("#autoFit")).to_have_attribute("aria-pressed", "true")
    page.set_viewport_size({"width": 1280, "height": 1080})
    page.wait_for_function("document.querySelector('#screen').naturalHeight > 840")
    page.locator("#lockSize").click()
    expect(page.locator("#autoFit")).to_have_attribute("aria-pressed", "false")
    expect(page.locator("#autoFit")).to_be_disabled()
    page.once("dialog", lambda dialog: dialog.dismiss())
    page.locator("#closeSession").click()
    expect(page.locator("#sessionSelect")).to_have_value("phone")
    page.once("dialog", lambda dialog: dialog.accept())
    page.locator("#closeSession").click()
    expect(page.locator("#empty")).to_be_visible()
    expect(page.locator("#sessionSelect")).to_have_value("")
    page.goto(sys.argv[1].replace("/phone", "/desktop") + "?drive=0")
    page.wait_for_function("document.querySelector('#screen').naturalWidth === 320")
    expect(page.locator("#drive, #fit, #lockSize")).to_have_count(0)
    page.goto(sys.argv[1].replace("/phone", "/desktop") + "?bare=1")
    page.wait_for_function("window.wayaiBare.frame?.width === 320")
    expect(page.locator("header")).to_have_count(0)
    assert not errors, errors


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path=shutil.which("chromium"))
    context = browser.new_context(viewport={"width": 1280, "height": 800})
    check_viewer(context.new_page())
    context.close()
    browser.close()
