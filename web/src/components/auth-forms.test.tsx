import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import type { AuthFormState } from "@/app/actions/auth";
import { LoginForm, RegisterForm } from "@/components/auth-forms";
import { UserBadgeView } from "@/components/user-badge-view";

describe("LoginForm", () => {
  it("submits email, password and the page to return to", async () => {
    const action = vi.fn(async (_: AuthFormState, formData: FormData): Promise<AuthFormState> => {
      expect(formData.get("email")).toBe("admin@example.org");
      expect(formData.get("password")).toBe("correct horse battery");
      expect(formData.get("next")).toBe("/games");
      return { email: "admin@example.org", message: "Invalid email or password." };
    });
    render(<LoginForm action={action} next="/games" />);

    await userEvent.type(screen.getByLabelText("Email"), "admin@example.org");
    await userEvent.type(screen.getByLabelText("Password"), "correct horse battery");
    await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Invalid email or password.");
    expect(action).toHaveBeenCalledOnce();
    expect(screen.getByLabelText("Email")).toHaveValue("admin@example.org");
    expect(screen.getByLabelText("Password")).toHaveValue("");
  });
});

describe("RegisterForm", () => {
  it("explains the first account and links field errors to their inputs", async () => {
    const action = vi.fn(
      async (): Promise<AuthFormState> => ({
        displayName: "P1",
        email: "p1@example.org",
        fieldErrors: { password: ["the password must contain at least 12 characters"] },
      }),
    );
    render(<RegisterForm action={action} firstUser />);

    await userEvent.type(screen.getByLabelText("Display name"), "P1");
    await userEvent.type(screen.getByLabelText("Email"), "p1@example.org");
    await userEvent.type(screen.getByLabelText("Password"), "short but ok");
    await userEvent.type(screen.getByLabelText("Repeat password"), "short but ok");
    await userEvent.click(screen.getByRole("button", { name: "Create administrator account" }));

    await screen.findByText("the password must contain at least 12 characters");
    const password = screen.getByLabelText("Password");
    expect(action).toHaveBeenCalledOnce();
    expect(password).toHaveAttribute("aria-invalid", "true");
    expect(password).toHaveAccessibleDescription(
      /12 to 128 characters.*the password must contain at least 12 characters/,
    );
    expect(screen.getByLabelText("Display name")).toHaveValue("P1");
  });
});

describe("UserBadgeView", () => {
  const user = {
    id: "1",
    email: "admin@example.org",
    displayName: "Player One",
    role: "admin" as const,
    createdAt: "2026-12-11T12:00:00Z",
  };

  it("shows who is signed in and offers to sign out", () => {
    render(<UserBadgeView current={{ state: "signed-in", user }} signOut={vi.fn()} />);
    expect(screen.getByText("Player One")).toBeInTheDocument();
    expect(screen.getByText("Administrator")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Sign out" })).toBeInTheDocument();
  });

  it("says when the account cannot be checked instead of guessing", () => {
    render(
      <UserBadgeView
        current={{ state: "unknown", reason: "The API is not reachable." }}
        signOut={vi.fn()}
      />,
    );
    expect(screen.getByRole("status")).toHaveTextContent("Account unavailable");
    expect(screen.queryByRole("button", { name: "Sign out" })).not.toBeInTheDocument();
  });
});
