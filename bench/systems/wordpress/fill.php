<?php
// wp eval-file fill.php: put in the posts of the benchmark, and print their IDs.
foreach (get_posts(['numberposts' => -1, 'post_type' => ['post', 'page'], 'post_status' => 'any']) as $old) {
    wp_delete_post($old->ID, true);
}
$ids = [];
foreach (json_decode(file_get_contents('/content/posts.json'), true) as $post) {
    $body = '';
    foreach ($post['blocks'] as $block) {
        $body .= $block['kind'] === 'h2'
            ? "<!-- wp:heading -->\n<h2 class=\"wp-block-heading\">{$block['text']}</h2>\n<!-- /wp:heading -->\n\n"
            : "<!-- wp:paragraph -->\n<p>{$block['text']}</p>\n<!-- /wp:paragraph -->\n\n";
    }
    $id = wp_insert_post([
        'post_title' => $post['title'],
        'post_name' => $post['slug'],
        'post_excerpt' => $post['summary'],
        'post_content' => $body,
        'post_status' => 'publish',
        'post_date_gmt' => gmdate('Y-m-d H:i:s', strtotime($post['date'])),
        'post_date' => gmdate('Y-m-d H:i:s', strtotime($post['date'])),
    ], true);
    if (is_wp_error($id)) {
        WP_CLI::error($id->get_error_message());
    }
    $ids[$post['slug']] = $id;
}
echo json_encode($ids);
