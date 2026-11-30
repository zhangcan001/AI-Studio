// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { GlobalConfirmHost } from "./GlobalConfirmHost";
import { requestConfirm } from "../services/confirmDialog";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("GlobalConfirmHost", () => {
  it("renders a themed modal dialog instead of calling native window.confirm when mounted", async () => {
    const nativeConfirm = vi.spyOn(window, "confirm").mockReturnValue(true);
    HTMLDialogElement.prototype.showModal = function () {
      this.setAttribute("open", "");
    };
    HTMLDialogElement.prototype.close = function () {
      this.removeAttribute("open");
    };

    render(<GlobalConfirmHost />);

    const pending = requestConfirm({
      title: "删除分镜",
      message: "确定删除这个分镜吗？",
      confirmLabel: "确认删除",
      cancelLabel: "保留",
      tone: "danger",
    });

    expect(await screen.findByText("确定删除这个分镜吗？")).toBeTruthy();
    expect(nativeConfirm).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "确认删除" }));
    await expect(pending).resolves.toBe(true);
    expect(screen.queryByText("确定删除这个分镜吗？")).toBeNull();
  });

  it("resolves false on cancel or Escape", async () => {
    HTMLDialogElement.prototype.showModal = function () {
      this.setAttribute("open", "");
    };
    HTMLDialogElement.prototype.close = function () {
      this.removeAttribute("open");
    };

    render(<GlobalConfirmHost />);
    const pending = requestConfirm("放弃未保存修改？");
    expect(await screen.findByText("放弃未保存修改？")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    await expect(pending).resolves.toBe(false);
  });
});
