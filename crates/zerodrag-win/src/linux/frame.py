def frame(request):
    import io
    import struct
    from PIL import Image, ImageGrab

    backend = kind()
    if backend == "x11":
        # ximagesrc negotiates MIT-SHM on local displays. Lossless data stays
        # in a pipe until masking. No temporary screenshot files.
        try:
            png = command("gst-launch-1.0", "-q", "ximagesrc", "num-buffers=1",
                          "use-damage=false", "show-pointer=false", "!", "videoconvert",
                          "!", "video/x-raw,format=RGB", "!", "pngenc", "compression-level=1",
                          "!", "fdsink", "fd=1")
            image = Image.open(io.BytesIO(png), formats=["PNG"])
            image.load()
        except (OSError, subprocess.SubprocessError):
            image = ImageGrab.grab(xdisplay=os.environ["DISPLAY"])
    else:
        # AT-SPI and compositor coordinates are logical. Do not silently shift
        # the origin or use grim's default (highest connected output) scale.
        if backend == "sway":
            monitors = [m["rect"] for m in json.loads(command("swaymsg", "-r", "-t", "get_outputs")) if m["active"]]
        else:
            monitors = json.loads(command("hyprctl", "-j", "monitors"))
        if any(min(m[axis] for m in monitors) != 0 for axis in ("x", "y")):
            raise RuntimeError("Unsupported Wayland output origin")
        image = Image.open(io.BytesIO(command("grim", "-s", "1", "-t", "ppm", "-")))
    image = image.convert("RGB")
    width, height = image.size
    def clip(box):
        left, top, right, bottom = box
        left, top = max(0, left), max(0, top)
        right, bottom = min(width, right), min(height, bottom)
        if right > left and bottom > top:
            return left, top, right, bottom

    if request["private"]:
        box = clip(foreground()["bounds"])
        if not box:
            raise RuntimeError("Foreground window is off screen")
        private = Image.new("RGB", image.size)
        private.paste(image.crop(box), box)
        image = private
    for box in request["excluded"] + request["passwords"]:
        region = clip(box)
        if region:
            image.paste((0, 0, 0), region)
    # Quantize a small thumbnail only after masking.
    roi = request["watch"] and clip(request["watch"])
    patch = image.crop(roi) if roi else image
    thumb = patch.resize((16, 16)).convert("L").tobytes()
    sys.stdout.buffer.write(struct.pack("<II", width, height) + thumb)
    sys.stdout.buffer.flush()
    image.save(sys.stdout.buffer, "JPEG", quality=78)


if __name__ == "__main__":
    operation = sys.argv[1]
    try:
        if operation == "capture":
            frame(json.load(sys.stdin))
        else:
            if operation == "windows":
                value = windows()
            elif operation == "focus":
                value = focus(int(sys.argv[2]))
            else:
                value = accessibility(operation, sys.stdin.read().strip())
            print(json.dumps(value))
    except Exception:
        # Exception strings and tool stderr may contain desktop data.
        sys.exit(1)

