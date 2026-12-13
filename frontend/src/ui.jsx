import { t } from "./language.js";
import React from "react";
import { Button as ShadcnButton } from "./components/ui/button";
import * as Dialog from "@radix-ui/react-dialog";
import { X } from "lucide-react";

export const Button = React.forwardRef(function Button(
  { variant = "secondary", size = "default", className = "", ...props },
  ref,
) {
  const shape = { default: "normal", icon: "icon" }[
    size
  ];
  return (
    <ShadcnButton
      ref={ref}
      variant={variant}
      size={size}
      className={`button ${shape} ${variant === "default" ? "primary" : variant} ${className}`}
      {...props}
    />
  );
});
export function Modal({ title, children, onClose, className = "" }) {
  return (
    <Dialog.Root
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content className={("modal " + className).trim()} aria-describedby={undefined}>
          <header>
            <Dialog.Title>{title}</Dialog.Title>
            <Dialog.Close asChild>
              <Button size="icon" variant="ghost" aria-label={t("닫기")}>
                <X />
              </Button>
            </Dialog.Close>
          </header>
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
