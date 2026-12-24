"""Screenshot, or pages of a PDF as images. One JSON request on stdin."""
import json
import os
import pathlib
import sys


def capture(request):
    from PIL import ImageGrab

    image = ImageGrab.grab(all_screens=bool(request.get("all_screens")))
    image = image.convert("RGB")
    width = request.get("width")
    if width and image.width > width:
        image = image.resize((width, round(image.height * width / image.width)))
    image.save(request["target"])
    # A Retina screen can weigh more than view_image takes.
    if os.path.getsize(request["target"]) > 10 * 1024 * 1024:
        image.thumbnail((2560, 2560))
        image.save(request["target"])
    return {"width": image.width, "height": image.height}


def render(request):
    import fitz

    folder = pathlib.Path(request["target"])
    files = []
    with fitz.open(request["path"]) as doc:
        total = doc.page_count
        first = int(request["first"])
        for index in range(first - 1, min(total, first - 1 + int(request["count"]))):
            file = folder / f"page-{index + 1}.png"
            doc[index].get_pixmap(dpi=200).save(file)
            files.append({"page": index + 1, "file": str(file)})
    return {"total": total, "files": files}


try:
    request = json.loads(sys.stdin.read())
    done = {"capture": capture, "render": render}[request["action"]](request)
    print(json.dumps(done, ensure_ascii=False))
except Exception as error:  # the caller reports the message to the model
    print(json.dumps({"error": f"{type(error).__name__}: {error}"}, ensure_ascii=False))
