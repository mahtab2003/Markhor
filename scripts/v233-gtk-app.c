/* v233 proof fixture: a real GTK3 application (the
 * sandbox has libgtk-3 but no mousepad/ristretto/
 * firefox and no GTK headers, so declarations are
 * written out and it links the system .so.0 directly).
 * It shows the surfaces a bundled GTK app shows:
 * headerbar with traffic-light titlebuttons, entry,
 * suggested + normal buttons, check, switch, list. */
typedef void GtkWidget;
extern void gtk_init(int *, char ***);
extern GtkWidget *gtk_window_new(int);
extern void gtk_window_set_title(GtkWidget *, const char *);
extern void gtk_window_set_default_size(GtkWidget *, int, int);
extern void gtk_window_set_titlebar(GtkWidget *, GtkWidget *);
extern GtkWidget *gtk_header_bar_new(void);
extern void gtk_header_bar_set_title(GtkWidget *, const char *);
extern void gtk_header_bar_set_show_close_button(GtkWidget *, int);
extern GtkWidget *gtk_box_new(int, int);
extern void gtk_container_add(GtkWidget *, GtkWidget *);
extern void gtk_box_pack_start(GtkWidget *, GtkWidget *, int, int, unsigned);
extern GtkWidget *gtk_label_new(const char *);
extern GtkWidget *gtk_entry_new(void);
extern void gtk_entry_set_text(GtkWidget *, const char *);
extern GtkWidget *gtk_button_new_with_label(const char *);
extern GtkWidget *gtk_check_button_new_with_label(const char *);
extern GtkWidget *gtk_switch_new(void);
extern void gtk_switch_set_active(GtkWidget *, int);
extern GtkWidget *gtk_list_box_new(void);
extern GtkWidget *gtk_list_box_row_new(void);
extern GtkWidget *gtk_separator_new(int);
extern void gtk_widget_show_all(GtkWidget *);
extern void gtk_main(void);
extern void *gtk_settings_get_default(void);
extern void g_object_get(void *, const char *, ...);
extern int fflush(void *);
extern int printf(const char *, ...);
extern void *gtk_widget_get_style_context(GtkWidget *);
extern void gtk_style_context_add_class(void *, const char *);
extern unsigned long g_signal_connect_data(void *, const char *,
    void *, void *, void *, int);

static void on_destroy(void) { __builtin_exit(0); }

int main(int argc, char **argv) {
    gtk_init(&argc, &argv);
    GtkWidget *win = gtk_window_new(0); /* GTK_WINDOW_TOPLEVEL */
    gtk_window_set_title(win, "GTK Proof");
    gtk_window_set_default_size(win, 520, 420);
    GtkWidget *header = gtk_header_bar_new();
    gtk_header_bar_set_title(header, "GTK Proof — Mousepad-class app");
    gtk_header_bar_set_show_close_button(header, 1);
    gtk_window_set_titlebar(win, header);
    GtkWidget *box = gtk_box_new(1, 10); /* vertical */
    gtk_container_add(win, box);
    gtk_box_pack_start(box, gtk_label_new("A real GTK3 application, themed by Markhor tokens"), 0, 0, 6);
    GtkWidget *entry = gtk_entry_new();
    gtk_entry_set_text(entry, "Search or type here");
    gtk_box_pack_start(box, entry, 0, 0, 2);
    GtkWidget *row = gtk_box_new(0, 8);
    GtkWidget *save = gtk_button_new_with_label("Save");
    gtk_style_context_add_class(gtk_widget_get_style_context(save),
        "suggested-action");
    gtk_box_pack_start(row, save, 0, 0, 2);
    gtk_box_pack_start(row, gtk_button_new_with_label("Cancel"), 0, 0, 2);
    GtkWidget *del = gtk_button_new_with_label("Delete");
    gtk_style_context_add_class(gtk_widget_get_style_context(del),
        "destructive-action");
    gtk_box_pack_start(row, del, 0, 0, 2);
    gtk_box_pack_start(box, row, 0, 0, 2);
    gtk_box_pack_start(box,
        gtk_check_button_new_with_label("Wrap text"), 0, 0, 2);
    GtkWidget *swrow = gtk_box_new(0, 8);
    gtk_box_pack_start(swrow, gtk_label_new("Wi-Fi"), 0, 0, 2);
    GtkWidget *sw = gtk_switch_new();
    gtk_switch_set_active(sw, 1);
    gtk_box_pack_start(swrow, sw, 0, 0, 2);
    gtk_box_pack_start(box, swrow, 0, 0, 2);
    GtkWidget *list = gtk_list_box_new();
    const char *items[] = {"Documents", "Pictures", "Downloads", 0};
    for (int i = 0; items[i]; i++) {
        GtkWidget *r = gtk_list_box_row_new();
        gtk_container_add(r, gtk_label_new(items[i]));
        gtk_container_add(list, r);
    }
    gtk_box_pack_start(box, list, 1, 1, 4);
    g_signal_connect_data(win, "destroy", (void *)on_destroy, 0, 0, 0);
    {
        char *theme = 0, *font = 0, *icons = 0;
        void *settings = gtk_settings_get_default();
        g_object_get(settings, "gtk-theme-name", &theme,
            "gtk-font-name", &font, "gtk-icon-theme-name", &icons, 0);
        printf("GTK_SETTINGS theme=%s font=%s icons=%s\n",
            theme, font, icons);
        fflush(0);
    }
    gtk_widget_show_all(win);
    gtk_main();
    return 0;
}
