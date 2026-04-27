import sys

from PIL import Image, ImageSequence
import numpy as np

 
def image_to_u16_big_endian_bytes(img, output_size) -> np.ndarray:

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
    return rgb565.byteswap()

def save_as_u16_rust_array(arr: np.ndarray, filename: str, NAME):
    if not filename.endswith(".rs"):
        raise ValueError("Filename should end with .rs")
    
    flat     = arr.flatten()
    hex_list = ", ".join(f"0x{x:04X}" for x in flat)

    with open(filename, "w") as f:
        f.write(f"pub const {NAME}: [u16; {len(flat)}] = ")

    with open(filename, "a") as f:
        f.write(f"[{hex_list}];")

def jpg_to_bytes(path_img, outfile, output_size = 240):
    rgb565_array: np.ndarray = image_to_u16_big_endian_bytes(Image.open(path_img), output_size)
    rgb565_array.tofile(f"{outfile}_u16_{output_size}x{output_size}.bin")

def jpg_to_rust(path_img, outfile, VAR_NAME: str = "PICTURE", output_size = 240):
    rgb565_array = image_to_u16_big_endian_bytes(Image.open(path_img), output_size)
    save_as_u16_rust_array(rgb565_array.byteswap(), outfile, VAR_NAME)

def gif_to_bytes(path_gif, outfile, output_size = 240):
    byte_arrays = []
    with Image.open(path_gif) as im:
    # Iterate through every frame in the GIF
        for frame in ImageSequence.Iterator(im):
            # width, height = frame.size
            # print("Processing:", width, height)
            # print("to:", output_size, output_size)
            # Save each frame as a separate PNG
            # frame.save(f"frame_{i}.png")
            flattened_byte_array = image_to_u16_big_endian_bytes(frame, output_size).flatten()
            byte_arrays.append(flattened_byte_array)
    
    frame_count = len(byte_arrays)
    pixels      = len(byte_arrays[0])
    gif_bytes   = np.concatenate(byte_arrays)
    gif_bytes.tofile(f"{outfile}_u16_{output_size}x{output_size}_N{frame_count}.bin")

    


if __name__ == "__main__":
    if len(sys.argv) == 1:
        print("Usage: main.py MODE INPUT OUTPUT SIZE [OPT:] VARIABLE ")
        print("MODE: JPG_TO_RUST | JPG_TO_BIN | GIF_TO_BIN")
        print("main.py JPG_TO_BIN cat.jpg cat 240 --> cat_u16_240x240.bin")
        print("main.py JPG_TO_RUST cat.jpg cat 240 CAT --> cat.rs with pub const CAT ...")
        sys.exit(0) 
    if len(sys.argv) < 5:
        raise ValueError("Usage: main.py MODE INPUT OUTPUT SIZE [OPT:] VARIABLE ")

    input_name = sys.argv[2]
    output_name = sys.argv[3]
    output_size = sys.argv[4]
    match sys.argv[1]:
        case "JPG_TO_RUST":
            VAR = "PICTURE" if len(sys.argv) == 5 else sys.argv[6]
            jpg_to_rust(input_name, output_name, VAR, int(output_size))
        case "JPG_TO_BIN":
            jpg_to_bytes(input_name, output_name, int(output_size))
        case "GIF_TO_BIN":
            gif_to_bytes(input_name, output_name, int(output_size))
                        
