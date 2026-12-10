extends Node3D
# Spinning cubes with uneven frame times and a short stutter every 3 s, so FPS and the lows vary.

var cubes: Array[MeshInstance3D] = []
var t := 0.0
var next_hitch := 3.0

func _ready() -> void:
	var mesh := BoxMesh.new()
	for i in 400:
		var c := MeshInstance3D.new()
		c.mesh = mesh
		c.position = Vector3((i % 20) - 10, (i / 20) - 10, -25)
		add_child(c)
		cubes.append(c)
	var cam := Camera3D.new()
	add_child(cam)
	var light := DirectionalLight3D.new()
	light.rotation_degrees = Vector3(-45, 30, 0)
	add_child(light)
	var label := Label.new()
	label.text = "Frame test - " + RenderingServer.get_current_rendering_driver_name()
	label.add_theme_font_size_override("font_size", 28)
	add_child(label)

func _process(delta: float) -> void:
	t += delta
	for c in cubes:
		c.rotate_y(delta * 1.5)
	OS.delay_msec(randi_range(2, 12))
	if t >= next_hitch:
		OS.delay_msec(60)
		next_hitch += 3.0
