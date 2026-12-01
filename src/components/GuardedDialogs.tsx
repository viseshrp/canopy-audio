import { useEffect, useRef } from 'react';
import { AlertTriangle, Power, Radio, RotateCcw, Waves } from 'lucide-react';

export type GuardedDialogKind =
  | { kind: 'multipoint'; targetEnabled: boolean }
  | { kind: 'optimizer' }
  | { kind: 'reset_defaults' }
  | { kind: 'power_off' }
  | null;

interface GuardedDialogsProps {
  activeDialog: GuardedDialogKind;
  onCancel: () => void;
  onConfirm: (dialog: NonNullable<GuardedDialogKind>) => void;
}

export function GuardedDialogs({ activeDialog, onCancel, onConfirm }: GuardedDialogsProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const el = dialogRef.current;
    if (!el) return;
    if (activeDialog && !el.open) {
      el.returnValue = '';
      el.showModal();
    } else if (!activeDialog && el.open) {
      el.close();
    }
  }, [activeDialog]);

  const handleClose = () => {
    const el = dialogRef.current;
    if (el) {
      el.returnValue = '';
    }
    onCancel();
  };

  const handleBackdropClick = (e: React.MouseEvent<HTMLDialogElement>) => {
    if (e.target === dialogRef.current) {
      dialogRef.current?.close();
    }
  };

  if (!activeDialog) {
    return <dialog ref={dialogRef} className="studio-dialog" aria-labelledby="guarded-dialog-title" />;
  }

  let title = '';
  let body = '';
  let confirmLabel = 'Confirm';
  let tone: 'warn' | 'danger' | 'info' = 'warn';
  let Icon = AlertTriangle;

  if (activeDialog.kind === 'multipoint') {
    title = activeDialog.targetEnabled
      ? 'Enable 2-Device Multipoint?'
      : 'Disable 2-Device Multipoint?';
    body = activeDialog.targetEnabled
      ? 'Enabling Multipoint restarts the headset Bluetooth radio (~5 seconds) so it can connect to two hosts simultaneously. High-bitrate LDAC is disabled while Multipoint is active.'
      : 'Disabling Multipoint restarts the headset Bluetooth radio (~5 seconds) and returns to single-host mode (allowing LDAC on supported hosts).';
    confirmLabel = activeDialog.targetEnabled ? 'Enable & Restart BT' : 'Disable & Restart BT';
    tone = 'warn';
    Icon = Radio;
  } else if (activeDialog.kind === 'optimizer') {
    title = 'Start Noise Canceling Optimizer?';
    body =
      'The headset will play approximately 11 seconds of audible acoustic calibration tones (9s personal ear-fit analysis + 2s atmospheric pressure check). Keep your headphones seated comfortably while running.';
    confirmLabel = 'Start 11s Calibration';
    tone = 'info';
    Icon = Waves;
  } else if (activeDialog.kind === 'reset_defaults') {
    title = 'Reset All Settings to Default?';
    body =
      'Restores headphone audio and control settings to factory defaults: ANC Full, Equalizer Off, DSEE Extreme Off, Sound Quality priority, Speak-to-Chat Off (Auto · 30s), Touch Panel On, Wear Detection On, Auto Power Off when removed, CUSTOM Button set to Ambient Sound Control, and Voice Guidance On. Bluetooth pairings, Multipoint, and your local EQ library are preserved.';
    confirmLabel = 'Reset to Defaults';
    tone = 'warn';
    Icon = RotateCcw;
  } else if (activeDialog.kind === 'power_off') {
    title = 'Power Off Headphones?';
    body =
      'This immediately powers down your connected headphones and terminates active Bluetooth audio and control links. You will need to press the physical power button to turn them back on.';
    confirmLabel = 'Power Off Now';
    tone = 'danger';
    Icon = Power;
  }

  return (
    <dialog
      ref={dialogRef}
      className="studio-dialog"
      aria-labelledby="guarded-dialog-title"
      aria-describedby="guarded-dialog-desc"
      onClose={handleClose}
      onClick={handleBackdropClick}
    >
      <div className="dialog-body">
        <div className="dialog-title-row">
          <div className={`dialog-icon ${tone}`}>
            <Icon size={20} aria-hidden="true" />
          </div>
          <h2 id="guarded-dialog-title" className="card-title">
            {title}
          </h2>
        </div>
        <p id="guarded-dialog-desc" className="card-subtitle" style={{ lineHeight: 1.55 }}>
          {body}
        </p>
      </div>
      <div className="dialog-actions">
        {/* Safe default autofocus on Cancel for destructive/disruptive confirmations */}
        <button
          type="button"
          className="btn"
          autoFocus
          onClick={() => dialogRef.current?.close()}
        >
          Cancel
        </button>
        <button
          type="button"
          className={tone === 'danger' ? 'btn btn-danger' : 'btn btn-primary'}
          onClick={() => {
            const current = activeDialog;
            dialogRef.current?.close();
            onConfirm(current);
          }}
        >
          {confirmLabel}
        </button>
      </div>
    </dialog>
  );
}
