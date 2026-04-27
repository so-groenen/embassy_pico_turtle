from PIL import Image, ImageSequence
import numpy as np

 
def process_image(img, output_size):

    img           = img.convert("RGB")
    width, height = img.size
    min_dim       = min(width, height)
    img           = img.crop((0, 0, min_dim, min_dim))

    if output_size:
        img = img.resize((output_size, output_size), Image.Resampling.LANCZOS)

    img_16 = np.array(img, dtype=np.uint16) * 257
    # (8-bit 0–255 scaled to 16-bit 0–65535)

    # pack into single 16-bit per pixel (RGB565 format)
    r = (img_16[:, :, 0] >> 11) & 0x1F
    g = (img_16[:, :, 1] >> 10) & 0x3F
    b = (img_16[:, :, 2] >> 11) & 0x1F

    rgb565 = (r << 11) | (g << 5) | b
    rgb565 = rgb565.astype(np.uint16)

    return rgb565

def save_as_u16_rust_array(arr: np.ndarray, filename: str, NAME):
    if not filename.endswith(".rs"):
        raise ValueError("Filename should end with .rs")
    
    flat     = arr.flatten()
    hex_list = ", ".join(f"0x{x:04X}" for x in flat)

    with open(filename, "w") as f:
        f.write(f"pub const {NAME}: [u16; {len(flat)}] = ")

    with open(filename, "a") as f:
        f.write(f"[{hex_list}];")

def jpg_to_rust(path_img, outfile, VAR_NAME: str = "PICTURE", output_size = 240):
    rgb565_array = process_image(Image.open(path_img), output_size)
    save_as_u16_rust_array(rgb565_array, outfile, VAR_NAME)

def gif_to_rust(path_gif, outfile, VAR_NAME: str = "PICTURE", output_size = 240):
    frames_hex = []
    with Image.open(path_gif) as im:
    # Iterate through every frame in the GIF
        for frame in ImageSequence.Iterator(im):
            # width, height = frame.size
            # print("Processing:", width, height)
            # print("to:", output_size, output_size)
            # Save each frame as a separate PNG
            # frame.save(f"frame_{i}.png")
            frames_hex.append(process_image(frame, output_size))
    
    frame_count = len(frames_hex)
    pixels      = len(frames_hex[0])
    with open(outfile, "w") as f:
        f.write(f"pub const {VAR_NAME}: [[u16; {pixels}]; {frame_count}] = [\n")

    # f = open(outfile, "a")
    with open(outfile, "a") as f:

        for n, hex_frame in enumerate(frames_hex):
            flat     = hex_frame.flatten()
            hex_list = ", ".join(f"0x{x:04X}" for x in flat)

            if n == len(frames_hex) - 1:
                # with open(outfile, "a") as f:
                f.write(f"[{hex_list}]")
            else:
                # with open(outfile, "a") as f:
                f.write(f"[{hex_list}],\n")
        with open(outfile, "a") as f:
            f.write("];")
    # f.close()


if __name__ == "__main__":
 
    # img = Image.open("images.jpeg")
    # rgb565_array = process_image(Image.open("images.jpeg"), output_size = 240)
    # save_as_u16_rust_array(rgb565_array, "output.rs", "PICTURE")
    
    gif_to_rust("anime-dance.gif", "devil.rs", VAR_NAME="DEVIL", output_size=240)