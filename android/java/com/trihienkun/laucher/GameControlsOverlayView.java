package com.trihienkun.laucher;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.text.Editable;
import android.text.InputType;
import android.view.Gravity;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputConnectionWrapper;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;

public final class GameControlsOverlayView extends FrameLayout {
    public static final int ACTION_REDRAW = 1 << 0;
    public static final int ACTION_OPEN_IME = 1 << 1;
    public static final int ACTION_CLOSE_IME = 1 << 2;
    public static final int ACTION_TOGGLE_HUB = 1 << 3;
    public static final int ACTION_OPEN_EDITOR = 1 << 4;
    public static final int ACTION_STOP_GAME = 1 << 5;
    public static final int ACTION_SCHEDULE_TICK = 1 << 6;

    private static final int DRAW_OP_ROUND_RECT = 1;
    private static final int DRAW_OP_CIRCLE = 2;
    private static final int DRAW_OP_LINE = 3;
    private static final int DRAW_OP_CURSOR_ARROW = 4;
    private static final int DRAW_OP_TEXT = 5;
    private static final int DRAW_OP_TRIANGLE = 6;

    private static final long TICK_INTERVAL_MS = 24L;

    public interface HostActions {
        void onToggleHub();

        void onOpenEditor();

        void onStopGame();

        void onSetWindowFocusable(boolean focusable);
    }

    private final HostActions hostActions;
    private final Handler uiHandler = new Handler(Looper.getMainLooper());
    private final CanvasLayer canvasLayer;
    private final ImeCaptureEditText imeEditText;
    private final float density;

    private int safeLeftPx = 0;
    private int safeTopPx = 0;
    private int safeRightPx = 0;
    private int safeBottomPx = 0;
    private boolean tickScheduled = false;
    private boolean imeOpen = false;
    private boolean disposed = false;

    private final Runnable tickRunnable = new Runnable() {
        @Override
        public void run() {
            tickScheduled = false;
            if (disposed || getVisibility() != View.VISIBLE) {
                return;
            }
            int actions = ThkNativeBridge.nativeOverlayTick(SystemClock.uptimeMillis());
            handleNativeActions(actions);
        }
    };

    public GameControlsOverlayView(Context context, float density, HostActions hostActions) {
        super(context);
        this.density = density > 0f ? density : 2.5f;
        this.hostActions = hostActions;

        setBackgroundColor(0x00000000);
        setFocusable(true);
        setFocusableInTouchMode(true);

        canvasLayer = new CanvasLayer(context);
        addView(
            canvasLayer,
            new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        );

        imeEditText = new ImeCaptureEditText(context);
        FrameLayout.LayoutParams imeLp = new FrameLayout.LayoutParams(1, 1);
        imeLp.gravity = Gravity.TOP | Gravity.START;
        addView(imeEditText, imeLp);
    }

    public void updateSafeInsets(int left, int top, int right, int bottom) {
        safeLeftPx = Math.max(0, left);
        safeTopPx = Math.max(0, top);
        safeRightPx = Math.max(0, right);
        safeBottomPx = Math.max(0, bottom);
        syncViewportToRust(getWidth(), getHeight());
        canvasLayer.invalidate();
    }

    public void handleNativeActions(int actions) {
        if (disposed || actions == 0) {
            return;
        }
        if ((actions & ACTION_OPEN_IME) != 0) {
            openIme();
        }
        if ((actions & ACTION_CLOSE_IME) != 0) {
            closeIme();
        }
        if ((actions & ACTION_REDRAW) != 0) {
            canvasLayer.invalidate();
        }
        if ((actions & ACTION_SCHEDULE_TICK) != 0) {
            scheduleTickIfNeeded();
        }
        if ((actions & ACTION_TOGGLE_HUB) != 0 && hostActions != null) {
            closeIme();
            hostActions.onToggleHub();
        }
        if ((actions & ACTION_OPEN_EDITOR) != 0 && hostActions != null) {
            closeIme();
            hostActions.onOpenEditor();
        }
        if ((actions & ACTION_STOP_GAME) != 0 && hostActions != null) {
            closeIme();
            hostActions.onStopGame();
        }
    }

    public boolean handleSystemBack() {
        if (imeOpen) {
            closeIme();
            return true;
        }
        long now = SystemClock.uptimeMillis();
        int a1 = ThkNativeBridge.nativeOverlayKeyEvent(KeyEvent.KEYCODE_BACK, true, 0, 0, false, now);
        int a2 = ThkNativeBridge.nativeOverlayKeyEvent(KeyEvent.KEYCODE_BACK, false, 0, 0, false, now + 1);
        handleNativeActions(a1 | a2);
        return true;
    }

    public void openIme() {
        if (disposed) {
            return;
        }
        imeOpen = true;
        ThkNativeBridge.nativeOverlaySetImeOpen(true);
        if (hostActions != null) {
            hostActions.onSetWindowFocusable(true);
        }
        imeEditText.clearComposingAndBuffer();
        imeEditText.setVisibility(View.VISIBLE);
        imeEditText.setFocusable(true);
        imeEditText.setFocusableInTouchMode(true);
        imeEditText.requestFocus();
        uiHandler.post(() -> {
            if (disposed || !imeOpen) {
                return;
            }
            imeEditText.requestFocus();
            InputMethodManager imm =
                (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null) {
                imm.showSoftInput(imeEditText, InputMethodManager.SHOW_IMPLICIT);
            }
        });
        canvasLayer.invalidate();
    }

    public void closeIme() {
        if (!imeOpen) {
            return;
        }
        imeOpen = false;
        imeEditText.flushRemainingComposingToRust();
        imeEditText.clearComposingAndBuffer();
        ThkNativeBridge.nativeOverlaySetImeOpen(false);
        InputMethodManager imm =
            (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.hideSoftInputFromWindow(imeEditText.getWindowToken(), 0);
        }
        imeEditText.clearFocus();
        if (hostActions != null) {
            hostActions.onSetWindowFocusable(false);
        }
        canvasLayer.invalidate();
    }

    public void dispose() {
        disposed = true;
        uiHandler.removeCallbacks(tickRunnable);
        tickScheduled = false;
        closeIme();
    }

    private void scheduleTickIfNeeded() {
        if (!tickScheduled && !disposed) {
            tickScheduled = true;
            uiHandler.postDelayed(tickRunnable, TICK_INTERVAL_MS);
        }
    }

    private void syncViewportToRust(int w, int h) {
        if (w <= 0 || h <= 0) {
            return;
        }
        ThkNativeBridge.nativeOverlayConfigureViewport(
            w,
            h,
            density,
            safeLeftPx,
            safeTopPx,
            safeRightPx,
            safeBottomPx
        );
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        syncViewportToRust(w, h);
        canvasLayer.invalidate();
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (disposed || event == null) {
            return super.dispatchKeyEvent(event);
        }
        int kc = event.getKeyCode();
        if (kc == KeyEvent.KEYCODE_VOLUME_UP
            || kc == KeyEvent.KEYCODE_VOLUME_DOWN
            || kc == KeyEvent.KEYCODE_VOLUME_MUTE
            || kc == KeyEvent.KEYCODE_POWER) {
            return super.dispatchKeyEvent(event);
        }
        if (imeOpen) {
            if (kc == KeyEvent.KEYCODE_BACK && event.getAction() == KeyEvent.ACTION_UP) {
                closeIme();
                return true;
            }
            return super.dispatchKeyEvent(event);
        }
        int action = event.getAction();
        if (action != KeyEvent.ACTION_DOWN && action != KeyEvent.ACTION_UP) {
            return super.dispatchKeyEvent(event);
        }
        if (action == KeyEvent.ACTION_DOWN && event.getRepeatCount() > 0) {
            return true;
        }
        int src = event.getSource();
        boolean isGamepad =
            (src & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD
                || (src & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK;
        int actions = ThkNativeBridge.nativeOverlayKeyEvent(
            kc,
            action == KeyEvent.ACTION_DOWN,
            event.getUnicodeChar(),
            event.getMetaState(),
            isGamepad,
            SystemClock.uptimeMillis()
        );
        handleNativeActions(actions);
        return true;
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        if (disposed || event == null) {
            return super.onGenericMotionEvent(event);
        }
        int src = event.getSource();
        boolean isMouse = (src & InputDevice.SOURCE_MOUSE) == InputDevice.SOURCE_MOUSE
            || (src & InputDevice.SOURCE_MOUSE_RELATIVE) == InputDevice.SOURCE_MOUSE_RELATIVE;
        boolean isGamepad = (src & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
            || (src & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD;
        if (!isMouse && !isGamepad) {
            return super.onGenericMotionEvent(event);
        }

        float scrollX = event.getAxisValue(MotionEvent.AXIS_HSCROLL);
        float scrollY = event.getAxisValue(MotionEvent.AXIS_VSCROLL);
        float ax0 = isGamepad ? event.getAxisValue(MotionEvent.AXIS_X) : 0f;
        float ax1 = isGamepad ? event.getAxisValue(MotionEvent.AXIS_Y) : 0f;
        float ax2 = isGamepad ? event.getAxisValue(MotionEvent.AXIS_Z) : 0f;
        float ax3 = isGamepad ? event.getAxisValue(MotionEvent.AXIS_RZ) : 0f;
        float lt = isGamepad
            ? Math.max(
                event.getAxisValue(MotionEvent.AXIS_LTRIGGER),
                event.getAxisValue(MotionEvent.AXIS_BRAKE)
            )
            : 0f;
        float rt = isGamepad
            ? Math.max(
                event.getAxisValue(MotionEvent.AXIS_RTRIGGER),
                event.getAxisValue(MotionEvent.AXIS_GAS)
            )
            : 0f;

        int actions = ThkNativeBridge.nativeOverlayGenericMotion(
            event.getActionMasked(),
            isMouse,
            isGamepad,
            event.getX(),
            event.getY(),
            scrollX,
            scrollY,
            ax0,
            ax1,
            ax2,
            ax3,
            lt * 2.0f - 1.0f,
            rt * 2.0f - 1.0f
        );
        handleNativeActions(actions);
        return true;
    }

    private final class CanvasLayer extends View {
        private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF rectF = new RectF();
        private final Path cursorPath = new Path();
        private final Path triPath = new Path();

        CanvasLayer(Context context) {
            super(context);
            fillPaint.setStyle(Paint.Style.FILL);
            strokePaint.setStyle(Paint.Style.STROKE);
            strokePaint.setStrokeJoin(Paint.Join.ROUND);
            strokePaint.setStrokeCap(Paint.Cap.ROUND);
            textPaint.setStyle(Paint.Style.FILL);
            textPaint.setTextAlign(Paint.Align.CENTER);
            textPaint.setFakeBoldText(true);
        }

        @Override
        public boolean onTouchEvent(MotionEvent event) {
            if (disposed || event == null) {
                return false;
            }
            int action = event.getActionMasked();
            long nowMs = SystemClock.uptimeMillis();
            int combined = 0;

            if (action == MotionEvent.ACTION_MOVE) {
                int count = event.getPointerCount();
                for (int i = 0; i < count; i++) {
                    combined |= ThkNativeBridge.nativeOverlayTouch(
                        MotionEvent.ACTION_MOVE,
                        event.getPointerId(i),
                        event.getX(i),
                        event.getY(i),
                        nowMs
                    );
                }
            } else if (action == MotionEvent.ACTION_CANCEL) {
                combined |= ThkNativeBridge.nativeOverlayTouch(
                    MotionEvent.ACTION_CANCEL,
                    -1,
                    0f,
                    0f,
                    nowMs
                );
            } else {
                int idx = event.getActionIndex();
                if (idx >= 0 && idx < event.getPointerCount()) {
                    combined |= ThkNativeBridge.nativeOverlayTouch(
                        action,
                        event.getPointerId(idx),
                        event.getX(idx),
                        event.getY(idx),
                        nowMs
                    );
                }
            }

            handleNativeActions(combined);
            return true;
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int opCount = ThkNativeBridge.nativeOverlayPrepareRenderFrame();
            if (opCount <= 0) {
                return;
            }
            int[] ints = ThkNativeBridge.nativeOverlayCopyRenderInts();
            float[] floats = ThkNativeBridge.nativeOverlayCopyRenderFloats();
            String[] strings = ThkNativeBridge.nativeOverlayCopyRenderStrings();
            if (ints == null || floats == null
                || ints.length < opCount * 4
                || floats.length < opCount * 6) {
                return;
            }

            for (int i = 0; i < opCount; i++) {
                int iBase = i * 4;
                int fBase = i * 6;
                int op = ints[iBase];
                int c1 = ints[iBase + 1];
                int c2 = ints[iBase + 2];
                int strIdx = ints[iBase + 3];

                switch (op) {
                    case DRAW_OP_ROUND_RECT: {
                        rectF.set(
                            floats[fBase],
                            floats[fBase + 1],
                            floats[fBase + 2],
                            floats[fBase + 3]
                        );
                        float radius = floats[fBase + 4];
                        float strokeW = floats[fBase + 5];
                        if ((c1 >>> 24) != 0) {
                            fillPaint.setColor(c1);
                            canvas.drawRoundRect(rectF, radius, radius, fillPaint);
                        }
                        if (strokeW > 0f && (c2 >>> 24) != 0) {
                            strokePaint.setColor(c2);
                            strokePaint.setStrokeWidth(strokeW);
                            canvas.drawRoundRect(rectF, radius, radius, strokePaint);
                        }
                        break;
                    }
                    case DRAW_OP_CIRCLE: {
                        float cx = floats[fBase];
                        float cy = floats[fBase + 1];
                        float r = floats[fBase + 2];
                        float strokeW = floats[fBase + 5];
                        if ((c1 >>> 24) != 0) {
                            fillPaint.setColor(c1);
                            canvas.drawCircle(cx, cy, r, fillPaint);
                        }
                        if (strokeW > 0f && (c2 >>> 24) != 0) {
                            strokePaint.setColor(c2);
                            strokePaint.setStrokeWidth(strokeW);
                            canvas.drawCircle(cx, cy, r, strokePaint);
                        }
                        break;
                    }
                    case DRAW_OP_LINE: {
                        float strokeW = floats[fBase + 5];
                        if (strokeW > 0f && (c2 >>> 24) != 0) {
                            strokePaint.setColor(c2);
                            strokePaint.setStrokeWidth(strokeW);
                            canvas.drawLine(
                                floats[fBase],
                                floats[fBase + 1],
                                floats[fBase + 2],
                                floats[fBase + 3],
                                strokePaint
                            );
                        }
                        break;
                    }
                    case DRAW_OP_TRIANGLE: {
                        triPath.reset();
                        triPath.moveTo(floats[fBase], floats[fBase + 1]);
                        triPath.lineTo(floats[fBase + 2], floats[fBase + 3]);
                        triPath.lineTo(floats[fBase + 4], floats[fBase + 5]);
                        triPath.close();
                        if ((c1 >>> 24) != 0) {
                            fillPaint.setColor(c1);
                            canvas.drawPath(triPath, fillPaint);
                        }
                        if ((c2 >>> 24) != 0) {
                            strokePaint.setColor(c2);
                            strokePaint.setStrokeWidth(Math.max(1.1f, 1.2f * density));
                            canvas.drawPath(triPath, strokePaint);
                        }
                        break;
                    }
                    case DRAW_OP_CURSOR_ARROW: {
                        float x = floats[fBase];
                        float y = floats[fBase + 1];
                        float sc = floats[fBase + 2];
                        cursorPath.reset();
                        cursorPath.moveTo(x, y);
                        cursorPath.lineTo(x, y + 18f * sc);
                        cursorPath.lineTo(x + 5f * sc, y + 14f * sc);
                        cursorPath.lineTo(x + 9.5f * sc, y + 21f * sc);
                        cursorPath.lineTo(x + 12.5f * sc, y + 19.2f * sc);
                        cursorPath.lineTo(x + 8f * sc, y + 12.2f * sc);
                        cursorPath.lineTo(x + 14f * sc, y + 12.2f * sc);
                        cursorPath.close();
                        fillPaint.setColor(c1);
                        canvas.drawPath(cursorPath, fillPaint);
                        strokePaint.setColor(c2);
                        strokePaint.setStrokeWidth(Math.max(1.2f, 1.4f * sc));
                        canvas.drawPath(cursorPath, strokePaint);
                        break;
                    }
                    case DRAW_OP_TEXT: {
                        if (strings != null && strIdx >= 0 && strIdx < strings.length) {
                            String txt = strings[strIdx];
                            if (txt != null && !txt.isEmpty()) {
                                float cx = floats[fBase];
                                float cy = floats[fBase + 1];
                                float sz = floats[fBase + 2];
                                textPaint.setColor(c1);
                                textPaint.setTextSize(sz);
                                Paint.FontMetrics fm = textPaint.getFontMetrics();
                                float baseline = cy - (fm.ascent + fm.descent) * 0.5f;
                                canvas.drawText(txt, cx, baseline, textPaint);
                            }
                        }
                        break;
                    }
                    default:
                        break;
                }
            }
        }
    }

    private final class ImeCaptureEditText extends EditText {
        ImeCaptureEditText(Context context) {
            super(context);
            setAlpha(0f);
            setBackground(null);
            setSingleLine(true);
            setCursorVisible(false);
            setInputType(
                InputType.TYPE_CLASS_TEXT
                    | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            );
            setImeOptions(
                EditorInfo.IME_FLAG_NO_EXTRACT_UI
                    | EditorInfo.IME_FLAG_NO_FULLSCREEN
                    | EditorInfo.IME_ACTION_DONE
            );
            setOnEditorActionListener((v, actionId, event) -> {
                if (actionId == EditorInfo.IME_ACTION_DONE
                    || actionId == EditorInfo.IME_ACTION_SEND
                    || actionId == EditorInfo.IME_ACTION_GO) {
                    flushRemainingComposingToRust();
                    long now = SystemClock.uptimeMillis();
                    int a1 = ThkNativeBridge.nativeOverlayKeyEvent(
                        KeyEvent.KEYCODE_ENTER,
                        true,
                        0,
                        0,
                        false,
                        now
                    );
                    int a2 = ThkNativeBridge.nativeOverlayKeyEvent(
                        KeyEvent.KEYCODE_ENTER,
                        false,
                        0,
                        0,
                        false,
                        now + 1
                    );
                    handleNativeActions(a1 | a2);
                    closeIme();
                    return true;
                }
                return false;
            });
        }

        void clearComposingAndBuffer() {
            Editable ed = getText();
            if (ed != null && ed.length() > 0) {
                ed.clear();
            }
        }

        void flushRemainingComposingToRust() {
            Editable ed = getText();
            if (ed == null || ed.length() == 0) {
                return;
            }
            String pending = ed.toString();
            ed.clear();
            if (!pending.isEmpty()) {
                int actions =
                    ThkNativeBridge.nativeOverlayImeCommit(pending, SystemClock.uptimeMillis());
                handleNativeActions(actions);
            }
        }

        @Override
        public boolean onKeyPreIme(int keyCode, KeyEvent event) {
            if (keyCode == KeyEvent.KEYCODE_BACK
                && event != null
                && event.getAction() == KeyEvent.ACTION_UP) {
                closeIme();
                return true;
            }
            return super.onKeyPreIme(keyCode, event);
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
            InputConnection base = super.onCreateInputConnection(outAttrs);
            if (base == null) {
                return null;
            }
            outAttrs.imeOptions |= EditorInfo.IME_FLAG_NO_EXTRACT_UI
                | EditorInfo.IME_FLAG_NO_FULLSCREEN;
            return new OverlayInputConnection(base);
        }

        private final class OverlayInputConnection extends InputConnectionWrapper {
            OverlayInputConnection(InputConnection target) {
                super(target, true);
            }

            @Override
            public boolean commitText(CharSequence text, int newCursorPosition) {
                boolean ok = super.commitText(text, newCursorPosition);
                flushRemainingComposingToRust();
                return ok;
            }

            @Override
            public boolean finishComposingText() {
                boolean ok = super.finishComposingText();
                flushRemainingComposingToRust();
                return ok;
            }

            @Override
            public boolean deleteSurroundingText(int beforeLength, int afterLength) {
                Editable ed = getText();
                if (ed != null && ed.length() > 0) {
                    return super.deleteSurroundingText(beforeLength, afterLength);
                }
                if (beforeLength > 0) {
                    int actions = ThkNativeBridge.nativeOverlayImeBackspace(
                        beforeLength,
                        SystemClock.uptimeMillis()
                    );
                    handleNativeActions(actions);
                }
                return true;
            }

            @Override
            public boolean sendKeyEvent(KeyEvent event) {
                if (event != null) {
                    int kc = event.getKeyCode();
                    if (kc == KeyEvent.KEYCODE_DEL) {
                        Editable ed = getText();
                        if (ed != null && ed.length() > 0) {
                            return super.sendKeyEvent(event);
                        }
                        if (event.getAction() == KeyEvent.ACTION_DOWN) {
                            int actions = ThkNativeBridge.nativeOverlayImeBackspace(
                                1,
                                SystemClock.uptimeMillis()
                            );
                            handleNativeActions(actions);
                        }
                        return true;
                    }
                    if (kc == KeyEvent.KEYCODE_ENTER) {
                        if (event.getAction() == KeyEvent.ACTION_DOWN) {
                            flushRemainingComposingToRust();
                        }
                        int actions = ThkNativeBridge.nativeOverlayKeyEvent(
                            KeyEvent.KEYCODE_ENTER,
                            event.getAction() == KeyEvent.ACTION_DOWN,
                            0,
                            event.getMetaState(),
                            false,
                            SystemClock.uptimeMillis()
                        );
                        handleNativeActions(actions);
                        return true;
                    }
                }
                return super.sendKeyEvent(event);
            }
        }
    }
}
